use crate::audio::dsp::equalizer::EqualizerDsp;
use crate::audio::stream_source::HttpRangeMediaSource;
use crate::config::EqualizerConfig;
use crate::models::{ResolvedAudioStream, SponsorSegment, SponsorSkipEvent};
use crate::plugins::precise_volume::volume_percent_to_gain;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use parking_lot::Mutex;
use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};
use symphonia::core::codecs::CodecParameters;
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::common::Tier;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, SeekMode, SeekTo, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::Time;
use symphonia_opus::OpusDecoder;

fn secs_to_time(secs: f64) -> Time {
    let clamped = secs.max(0.0);
    let whole = clamped.trunc() as i64;
    let nanos = ((clamped.fract() * 1_000_000_000.0) as u32).min(999_999_999);
    Time::try_new(whole, nanos).unwrap_or_else(|| Time::from(whole.max(0) as u32))
}

fn should_emit_track_ended(eof_reached: bool, ended_emitted: bool, queued_samples: usize) -> bool {
    eof_reached && !ended_emitted && queued_samples < 64
}

const MAX_CONSECUTIVE_IO_ERRORS: u32 = 3;
const MAX_CONSECUTIVE_DECODE_ERRORS: u32 = 16;

fn should_abort_on_error(is_io_error: bool, consecutive_errors: u32) -> bool {
    let limit = if is_io_error {
        MAX_CONSECUTIVE_IO_ERRORS
    } else {
        MAX_CONSECUTIVE_DECODE_ERRORS
    };
    consecutive_errors >= limit
}

const MAX_PCM_BUFFER_SAMPLES: usize = 48_000 * 2 * 3; // ~3 seconds stereo buffer
const MAX_OUTPUT_REBUILD_ATTEMPTS: u32 = 5;
const OUTPUT_REBUILD_BACKOFF: Duration = Duration::from_millis(500);

struct OutputRecoveryTracker {
    failed_attempts: u32,
    last_attempt: Option<Instant>,
    exhausted_notified: bool,
}

impl OutputRecoveryTracker {
    fn new() -> Self {
        Self {
            failed_attempts: 0,
            last_attempt: None,
            exhausted_notified: false,
        }
    }

    fn can_attempt_at(&self, now: Instant) -> bool {
        if self.failed_attempts >= MAX_OUTPUT_REBUILD_ATTEMPTS {
            return false;
        }
        match self.last_attempt {
            None => true,
            Some(last) => now.saturating_duration_since(last) >= OUTPUT_REBUILD_BACKOFF,
        }
    }

    fn record_failure(&mut self, now: Instant) -> bool {
        self.failed_attempts = self.failed_attempts.saturating_add(1);
        self.last_attempt = Some(now);
        if self.failed_attempts >= MAX_OUTPUT_REBUILD_ATTEMPTS && !self.exhausted_notified {
            self.exhausted_notified = true;
            true
        } else {
            false
        }
    }

    fn record_success(&mut self) {
        self.reset();
    }

    fn reset(&mut self) {
        self.failed_attempts = 0;
        self.last_attempt = None;
        self.exhausted_notified = false;
    }
}

#[derive(Debug, Clone)]
pub enum AudioCommand {
    Load {
        stream: ResolvedAudioStream,
        local_path: Option<std::path::PathBuf>,
        start_secs: f64,
        auto_play: bool,
    },
    Play,
    Pause,
    Stop,
    Seek(f64),
    SetVolume {
        volume_percent: f32,
        exponential: bool,
        muted: bool,
    },
    UpdateEq(EqualizerConfig),
    SetSponsorSegments(Vec<SponsorSegment>),
    UndoSponsorSkip {
        uuid: String,
        seek_to_secs: f64,
    },
}

#[derive(Debug, Clone)]
pub enum AudioEvent {
    Position {
        position_secs: f64,
        duration_secs: f64,
        is_playing: bool,
        is_buffering: bool,
    },
    TrackEnded,
    SponsorSkipped(SponsorSkipEvent),
    Error(String),
}

struct SharedAudioPipe {
    pcm_queue: Mutex<VecDeque<f32>>,
    eq: Mutex<EqualizerDsp>,
    is_playing: AtomicBool,
    target_gain_bits: AtomicU64,
    samples_played: AtomicU64,
    output_sample_rate: AtomicU32,
}

impl SharedAudioPipe {
    fn set_target_gain(&self, gain: f32) {
        self.target_gain_bits
            .store((gain as f64).to_bits(), Ordering::Relaxed);
    }

    fn target_gain(&self) -> f64 {
        f64::from_bits(self.target_gain_bits.load(Ordering::Relaxed))
    }
}

pub struct AudioEngineHandle {
    cmd_tx: mpsc::Sender<AudioCommand>,
}

impl AudioEngineHandle {
    pub fn spawn(
        http: reqwest::Client,
        runtime: tokio::runtime::Handle,
        initial_eq: EqualizerConfig,
        initial_volume: f32,
        initial_exp: bool,
        event_cb: impl Fn(AudioEvent) + Send + 'static,
    ) -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel();
        thread::Builder::new()
            .name("bragi-audio-engine".into())
            .spawn(move || {
                run_audio_thread(
                    http,
                    runtime,
                    initial_eq,
                    initial_volume,
                    initial_exp,
                    cmd_rx,
                    event_cb,
                );
            })
            .expect("failed to spawn audio engine thread");

        Self { cmd_tx }
    }

    pub fn send(&self, cmd: AudioCommand) {
        let _ = self.cmd_tx.send(cmd);
    }
}

fn build_codec_registry() -> CodecRegistry {
    let mut registry = CodecRegistry::new();
    symphonia::default::register_enabled_codecs(&mut registry);
    registry.register_audio_decoder_at_tier::<OpusDecoder>(Tier::Fallback);
    registry
}

fn open_output_stream(
    pipe: &Arc<SharedAudioPipe>,
    stream_error: &Arc<AtomicBool>,
) -> Result<(cpal::Stream, u32), String> {
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| "No default audio output device found".to_string())?;
    let supported_cfg = device
        .default_output_config()
        .map_err(|e| format!("Failed to query audio output config: {e}"))?;

    let out_sample_rate = supported_cfg.sample_rate();
    let out_channels = supported_cfg.channels() as usize;

    let pipe_cb = Arc::clone(pipe);
    let err_flag = Arc::clone(stream_error);
    let smooth_vol_alpha = 1.0 - (-1.0 / (0.012 * out_sample_rate.max(1) as f64)).exp();
    let mut current_gain = pipe_cb.target_gain();

    let stream_config: cpal::StreamConfig = supported_cfg.into();
    let stream = device
        .build_output_stream(
            stream_config,
            move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                let playing = pipe_cb.is_playing.load(Ordering::Relaxed);
                if !playing {
                    data.fill(0.0);
                    return;
                }

                let target_gain = pipe_cb.target_gain();
                let mut q = pipe_cb.pcm_queue.lock();
                let mut eq = pipe_cb.eq.lock();
                let frames = data.len() / out_channels.max(1);
                let mut consumed_frames = 0u64;

                for frame_idx in 0..frames {
                    let (raw_l, raw_r) = if q.len() >= 2 {
                        consumed_frames += 1;
                        (q.pop_front().unwrap_or(0.0), q.pop_front().unwrap_or(0.0))
                    } else {
                        (0.0, 0.0)
                    };

                    current_gain += (target_gain - current_gain) * smooth_vol_alpha;
                    let (eq_l, eq_r) = eq.process_stereo(raw_l, raw_r);
                    let out_l = (eq_l as f64 * current_gain) as f32;
                    let out_r = (eq_r as f64 * current_gain) as f32;

                    let base = frame_idx * out_channels;
                    if out_channels == 1 {
                        data[base] = (out_l + out_r) * 0.5;
                    } else {
                        data[base] = out_l;
                        data[base + 1] = out_r;
                        for ch in 2..out_channels {
                            data[base + ch] = 0.0;
                        }
                    }
                }

                if consumed_frames > 0 {
                    pipe_cb
                        .samples_played
                        .fetch_add(consumed_frames, Ordering::Relaxed);
                }
            },
            move |err| {
                tracing::warn!("CPAL audio output error (scheduling device recovery): {err}");
                err_flag.store(true, Ordering::Release);
            },
            None,
        )
        .map_err(|e| format!("Failed to start Windows audio output: {e}"))?;

    stream
        .play()
        .map_err(|e| format!("Failed to start audio stream: {e}"))?;

    Ok((stream, out_sample_rate))
}

fn run_audio_thread(
    http: reqwest::Client,
    runtime: tokio::runtime::Handle,
    mut eq_cfg: EqualizerConfig,
    initial_volume: f32,
    initial_exp: bool,
    cmd_rx: mpsc::Receiver<AudioCommand>,
    event_cb: impl Fn(AudioEvent) + Send + 'static,
) {
    let default_sample_rate = 48_000u32;
    let pipe = Arc::new(SharedAudioPipe {
        pcm_queue: Mutex::new(VecDeque::with_capacity(MAX_PCM_BUFFER_SAMPLES)),
        eq: Mutex::new(EqualizerDsp::new(default_sample_rate as f64, &eq_cfg)),
        is_playing: AtomicBool::new(false),
        target_gain_bits: AtomicU64::new(
            (volume_percent_to_gain(initial_volume, initial_exp) as f64).to_bits(),
        ),
        samples_played: AtomicU64::new(0),
        output_sample_rate: AtomicU32::new(default_sample_rate),
    });

    let stream_error_flag = Arc::new(AtomicBool::new(false));
    let mut recovery = OutputRecoveryTracker::new();
    let mut output_stream: Option<cpal::Stream> =
        match open_output_stream(&pipe, &stream_error_flag) {
            Ok((stream, rate)) => {
                pipe.output_sample_rate.store(rate, Ordering::Relaxed);
                *pipe.eq.lock() = EqualizerDsp::new(rate as f64, &eq_cfg);
                Some(stream)
            }
            Err(err) => {
                tracing::warn!("Initial audio output stream unavailable: {err}");
                event_cb(AudioEvent::Error(err));
                None
            }
        };

    let codec_registry = build_codec_registry();

    struct ActiveDecoder {
        format: Box<dyn symphonia::core::formats::FormatReader>,
        decoder: Box<dyn symphonia::core::codecs::audio::AudioDecoder>,
        track_id: u32,
        src_rate: u32,
        src_channels: usize,
        duration_secs: f64,
        base_position_secs: f64,
        eof_reached: bool,
        ended_emitted: bool,
        consecutive_errors: u32,
    }

    let mut active: Option<ActiveDecoder> = None;
    let mut sponsor_segments: Vec<SponsorSegment> = Vec::new();
    let mut ignored_sponsor_uuids: HashSet<String> = HashSet::new();
    let mut last_tick = std::time::Instant::now();
    let mut scratch_interleaved: Vec<f32> = Vec::with_capacity(8192);

    loop {
        // 1. Drain pending commands
        while let Ok(cmd) = cmd_rx.try_recv() {
            match cmd {
                AudioCommand::Load {
                    stream,
                    local_path,
                    start_secs,
                    auto_play,
                } => {
                    recovery.reset();
                    pipe.is_playing.store(false, Ordering::Relaxed);
                    pipe.pcm_queue.lock().clear();
                    pipe.eq.lock().reset_state();
                    pipe.samples_played.store(0, Ordering::Relaxed);
                    ignored_sponsor_uuids.clear();
                    active = None;

                    event_cb(AudioEvent::Position {
                        position_secs: start_secs,
                        duration_secs: stream.duration_secs.max(0.0),
                        is_playing: auto_play,
                        is_buffering: true,
                    });

                    let local_file_path = local_path.clone();
                    let mut used_local_file = false;
                    let source_res: Result<Box<dyn MediaSource>, std::io::Error> = match local_path
                    {
                        Some(path) => match std::fs::File::open(&path) {
                            Ok(file) => {
                                used_local_file = true;
                                Ok(Box::new(file))
                            }
                            Err(file_err) => {
                                tracing::warn!(
                                    "Failed to open cached audio file {}: {file_err}",
                                    path.display()
                                );
                                let _ = std::fs::remove_file(&path);
                                if !stream.url.is_empty() {
                                    HttpRangeMediaSource::open(
                                        stream.url.clone(),
                                        stream.content_length,
                                        stream.user_agent.clone(),
                                        http.clone(),
                                        runtime.clone(),
                                    )
                                    .map(|s| Box::new(s) as Box<dyn MediaSource>)
                                } else {
                                    Err(file_err)
                                }
                            }
                        },
                        None => HttpRangeMediaSource::open(
                            stream.url.clone(),
                            stream.content_length,
                            stream.user_agent.clone(),
                            http.clone(),
                            runtime.clone(),
                        )
                        .map(|s| Box::new(s) as Box<dyn MediaSource>),
                    };

                    const CORRUPT_CACHE_ERROR: &str =
                        "Cached audio file was unreadable and removed — play again to re-stream";

                    match source_res {
                        Ok(source) => {
                            let mss =
                                MediaSourceStream::new(source, MediaSourceStreamOptions::default());
                            let mut hint = Hint::new();
                            if stream.mime_type.contains("webm") {
                                hint.with_extension("webm");
                            } else if stream.mime_type.contains("mp4") {
                                hint.with_extension("m4a");
                            }

                            match symphonia::default::get_probe().probe(
                                &hint,
                                mss,
                                FormatOptions::default(),
                                MetadataOptions::default(),
                            ) {
                                Ok(mut format) => {
                                    let track_info =
                                        format.first_track(TrackType::Audio).and_then(|t| {
                                            if let Some(CodecParameters::Audio(ap)) =
                                                &t.codec_params
                                            {
                                                let dur = t
                                                    .num_frames
                                                    .zip(t.time_base)
                                                    .map(|(f, tb)| {
                                                        f as f64
                                                            * (tb.numer.get() as f64
                                                                / tb.denom.get() as f64)
                                                    })
                                                    .unwrap_or(0.0);
                                                Some((t.id, ap.clone(), dur))
                                            } else {
                                                None
                                            }
                                        });

                                    match track_info {
                                        Some((track_id, audio_params, probed_dur)) => {
                                            let duration_secs = if probed_dur > 1.0 {
                                                probed_dur
                                            } else {
                                                stream.duration_secs.max(0.0)
                                            };
                                            let src_rate = audio_params
                                                .sample_rate
                                                .unwrap_or(stream.info.sample_rate.max(48_000));
                                            let src_channels = audio_params
                                                .channels
                                                .as_ref()
                                                .map(|c| c.count())
                                                .unwrap_or(2)
                                                .max(1);

                                            match codec_registry.make_audio_decoder(
                                                &audio_params,
                                                &AudioDecoderOptions::default(),
                                            ) {
                                                Ok(mut decoder) => {
                                                    let mut actual_start = 0.0;
                                                    if start_secs > 0.25 {
                                                        let seek_time = secs_to_time(start_secs);
                                                        if format
                                                            .seek(
                                                                SeekMode::Coarse,
                                                                SeekTo::Time {
                                                                    time: seek_time,
                                                                    track_id: Some(track_id),
                                                                },
                                                            )
                                                            .is_ok()
                                                        {
                                                            decoder.reset();
                                                            actual_start = start_secs;
                                                        }
                                                    }

                                                    active = Some(ActiveDecoder {
                                                        format,
                                                        decoder,
                                                        track_id,
                                                        src_rate,
                                                        src_channels,
                                                        duration_secs,
                                                        base_position_secs: actual_start,
                                                        eof_reached: false,
                                                        ended_emitted: false,
                                                        consecutive_errors: 0,
                                                    });
                                                    pipe.is_playing
                                                        .store(auto_play, Ordering::Relaxed);
                                                    event_cb(AudioEvent::Position {
                                                        position_secs: actual_start,
                                                        duration_secs,
                                                        is_playing: auto_play,
                                                        is_buffering: false,
                                                    });
                                                }
                                                Err(e) => {
                                                    // Drop FormatReader first so Windows releases the file handle before unlink.
                                                    drop(format);
                                                    if used_local_file {
                                                        if let Some(ref path) = local_file_path {
                                                            tracing::warn!(
                                                                "Removing unreadable cached audio file {} after codec init error ({}): {e}",
                                                                path.display(),
                                                                stream.info.codec
                                                            );
                                                            let _ = std::fs::remove_file(path);
                                                        }
                                                    }
                                                    let msg = if used_local_file
                                                        && stream.url.is_empty()
                                                    {
                                                        CORRUPT_CACHE_ERROR.into()
                                                    } else {
                                                        format!(
                                                            "Audio codec init failed ({}): {e}",
                                                            stream.info.codec
                                                        )
                                                    };
                                                    event_cb(AudioEvent::Error(msg));
                                                }
                                            }
                                        }
                                        None => {
                                            // Drop FormatReader first so Windows releases the file handle before unlink.
                                            drop(format);
                                            if used_local_file {
                                                if let Some(ref path) = local_file_path {
                                                    tracing::warn!(
                                                        "Removing cached audio file {} with no decodable audio track",
                                                        path.display()
                                                    );
                                                    let _ = std::fs::remove_file(path);
                                                }
                                            }
                                            let msg = if used_local_file && stream.url.is_empty() {
                                                CORRUPT_CACHE_ERROR.into()
                                            } else {
                                                "No decodable audio track in stream".into()
                                            };
                                            event_cb(AudioEvent::Error(msg));
                                        }
                                    }
                                }
                                Err(e) => {
                                    // `probe` consumed and dropped `mss`, so the file handle is closed.
                                    if used_local_file {
                                        if let Some(ref path) = local_file_path {
                                            tracing::warn!(
                                                "Removing unreadable cached audio file {} after probe error: {e}",
                                                path.display()
                                            );
                                            let _ = std::fs::remove_file(path);
                                        }
                                    }
                                    let msg = if used_local_file && stream.url.is_empty() {
                                        CORRUPT_CACHE_ERROR.into()
                                    } else {
                                        format!("Failed to probe audio container: {e}")
                                    };
                                    event_cb(AudioEvent::Error(msg));
                                }
                            }
                        }
                        Err(e) => {
                            let msg = if local_file_path.is_some() && stream.url.is_empty() {
                                CORRUPT_CACHE_ERROR.into()
                            } else {
                                format!("Failed to open audio stream: {e}")
                            };
                            event_cb(AudioEvent::Error(msg));
                        }
                    }
                }
                AudioCommand::Play => {
                    recovery.reset();
                    if let Some(dec) = active.as_mut() {
                        if dec.ended_emitted
                            || (dec.eof_reached && pipe.pcm_queue.lock().is_empty())
                        {
                            match dec.format.seek(
                                SeekMode::Coarse,
                                SeekTo::Time {
                                    time: secs_to_time(0.0),
                                    track_id: Some(dec.track_id),
                                },
                            ) {
                                Ok(_) => {
                                    dec.decoder.reset();
                                    dec.base_position_secs = 0.0;
                                    dec.eof_reached = false;
                                    dec.ended_emitted = false;
                                    dec.consecutive_errors = 0;
                                    pipe.pcm_queue.lock().clear();
                                    pipe.samples_played.store(0, Ordering::Relaxed);
                                    ignored_sponsor_uuids.clear();
                                    pipe.is_playing.store(true, Ordering::Relaxed);
                                }
                                Err(e) => {
                                    pipe.is_playing.store(false, Ordering::Relaxed);
                                    event_cb(AudioEvent::Error(format!(
                                        "Failed to rewind track for replay: {e}"
                                    )));
                                }
                            }
                        } else {
                            pipe.is_playing.store(true, Ordering::Relaxed);
                        }
                    } else {
                        pipe.is_playing.store(true, Ordering::Relaxed);
                    }
                }
                AudioCommand::Pause => {
                    pipe.is_playing.store(false, Ordering::Relaxed);
                }
                AudioCommand::Stop => {
                    pipe.is_playing.store(false, Ordering::Relaxed);
                    pipe.pcm_queue.lock().clear();
                    pipe.samples_played.store(0, Ordering::Relaxed);
                    active = None;
                }
                AudioCommand::Seek(secs) => {
                    if let Some(dec) = active.as_mut() {
                        let clamped = secs.max(0.0);
                        let seek_time = secs_to_time(clamped);
                        if dec
                            .format
                            .seek(
                                SeekMode::Coarse,
                                SeekTo::Time {
                                    time: seek_time,
                                    track_id: Some(dec.track_id),
                                },
                            )
                            .is_ok()
                        {
                            dec.decoder.reset();
                            dec.base_position_secs = clamped;
                            dec.eof_reached = false;
                            dec.ended_emitted = false;
                            dec.consecutive_errors = 0;
                            pipe.pcm_queue.lock().clear();
                            pipe.samples_played.store(0, Ordering::Relaxed);
                            event_cb(AudioEvent::Position {
                                position_secs: clamped,
                                duration_secs: dec.duration_secs,
                                is_playing: pipe.is_playing.load(Ordering::Relaxed),
                                is_buffering: false,
                            });
                        }
                    }
                }
                AudioCommand::SetVolume {
                    volume_percent,
                    exponential,
                    muted,
                } => {
                    let gain = if muted {
                        0.0
                    } else {
                        volume_percent_to_gain(volume_percent, exponential)
                    };
                    pipe.set_target_gain(gain);
                }
                AudioCommand::UpdateEq(new_cfg) => {
                    eq_cfg = new_cfg;
                    pipe.eq.lock().apply_config(&eq_cfg, false);
                }
                AudioCommand::SetSponsorSegments(segs) => {
                    sponsor_segments = segs;
                }
                AudioCommand::UndoSponsorSkip { uuid, seek_to_secs } => {
                    ignored_sponsor_uuids.insert(uuid);
                    if let Some(dec) = active.as_mut() {
                        let clamped = seek_to_secs.max(0.0);
                        if dec
                            .format
                            .seek(
                                SeekMode::Coarse,
                                SeekTo::Time {
                                    time: secs_to_time(clamped),
                                    track_id: Some(dec.track_id),
                                },
                            )
                            .is_ok()
                        {
                            dec.decoder.reset();
                            dec.base_position_secs = clamped;
                            dec.eof_reached = false;
                            dec.ended_emitted = false;
                            dec.consecutive_errors = 0;
                            pipe.pcm_queue.lock().clear();
                            pipe.samples_played.store(0, Ordering::Relaxed);
                        }
                    }
                }
            }
        }

        // 1b. Handle CPAL output stream errors and recover the default device if needed
        let now = Instant::now();
        let had_stream_error = stream_error_flag.swap(false, Ordering::AcqRel);
        if had_stream_error {
            output_stream = None;
            if let Some(dec) = active.as_mut() {
                let played = pipe.samples_played.swap(0, Ordering::Relaxed);
                let prev_rate = pipe.output_sample_rate.load(Ordering::Relaxed).max(1) as f64;
                dec.base_position_secs += played as f64 / prev_rate;
            }
            pipe.pcm_queue.lock().clear();
        }

        if output_stream.is_none()
            && (had_stream_error || (active.is_some() && pipe.is_playing.load(Ordering::Relaxed)))
            && recovery.can_attempt_at(now)
        {
            match open_output_stream(&pipe, &stream_error_flag) {
                Ok((new_stream, new_rate)) => {
                    let prev_rate = pipe.output_sample_rate.swap(new_rate, Ordering::Relaxed);
                    if new_rate != prev_rate {
                        *pipe.eq.lock() = EqualizerDsp::new(new_rate as f64, &eq_cfg);
                    }
                    output_stream = Some(new_stream);
                    recovery.record_success();
                    tracing::info!("Audio output stream recovered at {new_rate} Hz");
                }
                Err(err) => {
                    tracing::warn!("Audio output recovery attempt failed: {err}");
                    if recovery.record_failure(now) {
                        pipe.is_playing.store(false, Ordering::Relaxed);
                        event_cb(AudioEvent::Error(format!(
                            "Audio output device unavailable: {err}"
                        )));
                    }
                }
            }
        }

        // 2. Decode packets ahead to keep the CPAL PCM ring comfortably fed
        let mut abort_error: Option<String> = None;
        if let Some(dec) = active.as_mut() {
            if !dec.ended_emitted {
                let queued = pipe.pcm_queue.lock().len();
                if !dec.eof_reached && queued < MAX_PCM_BUFFER_SAMPLES / 2 {
                    match dec.format.next_packet() {
                        Ok(Some(packet)) => {
                            dec.consecutive_errors = 0;
                            if packet.track_id == dec.track_id {
                                if let Ok(audio_buf) = dec.decoder.decode(&packet) {
                                    scratch_interleaved.clear();
                                    audio_buf.copy_to_vec_interleaved(&mut scratch_interleaved);
                                    if !scratch_interleaved.is_empty() {
                                        let stereo = convert_and_resample_to_stereo(
                                            &scratch_interleaved,
                                            dec.src_channels,
                                            dec.src_rate,
                                            pipe.output_sample_rate.load(Ordering::Relaxed).max(1),
                                        );
                                        pipe.pcm_queue.lock().extend(stereo);
                                    }
                                }
                            }
                        }
                        Ok(None) => {
                            dec.eof_reached = true;
                        }
                        Err(symphonia::core::errors::Error::IoError(ref e))
                            if e.kind() == std::io::ErrorKind::UnexpectedEof =>
                        {
                            dec.eof_reached = true;
                        }
                        Err(symphonia::core::errors::Error::IoError(ref e)) => {
                            dec.consecutive_errors += 1;
                            if should_abort_on_error(true, dec.consecutive_errors) {
                                abort_error = Some(format!("Audio stream interrupted: {e}"));
                            }
                        }
                        Err(e) => {
                            dec.consecutive_errors += 1;
                            if should_abort_on_error(false, dec.consecutive_errors) {
                                abort_error = Some(format!("Audio decode failed: {e}"));
                            }
                        }
                    }
                }

                if abort_error.is_none() {
                    // Compute live playback position
                    let played_frames = pipe.samples_played.load(Ordering::Relaxed);
                    let output_rate = pipe.output_sample_rate.load(Ordering::Relaxed).max(1) as f64;
                    let pos_secs = dec.base_position_secs + (played_frames as f64 / output_rate);

                    // SponsorBlock frame-accurate auto-skip check
                    if pipe.is_playing.load(Ordering::Relaxed) && !sponsor_segments.is_empty() {
                        if let Some(seg) = sponsor_segments.iter().find(|s| {
                            !ignored_sponsor_uuids.contains(&s.uuid)
                                && pos_secs >= s.start
                                && pos_secs < (s.end - 0.35)
                        }) {
                            let target = seg.end;
                            let evt = SponsorSkipEvent {
                                category: seg.category.clone(),
                                from_secs: pos_secs,
                                to_secs: target,
                                uuid: seg.uuid.clone(),
                            };
                            if dec
                                .format
                                .seek(
                                    SeekMode::Coarse,
                                    SeekTo::Time {
                                        time: secs_to_time(target),
                                        track_id: Some(dec.track_id),
                                    },
                                )
                                .is_ok()
                            {
                                dec.decoder.reset();
                                dec.base_position_secs = target;
                                dec.eof_reached = false;
                                dec.ended_emitted = false;
                                dec.consecutive_errors = 0;
                                pipe.pcm_queue.lock().clear();
                                pipe.samples_played.store(0, Ordering::Relaxed);
                                event_cb(AudioEvent::SponsorSkipped(evt));
                            }
                        }
                    }

                    // Check end-of-track
                    if should_emit_track_ended(
                        dec.eof_reached,
                        dec.ended_emitted,
                        pipe.pcm_queue.lock().len(),
                    ) {
                        dec.ended_emitted = true;
                        pipe.is_playing.store(false, Ordering::Relaxed);
                        event_cb(AudioEvent::TrackEnded);
                        continue;
                    }

                    // Emit smooth ~12Hz UI position ticks (needed for Apple Music karaoke sweep!)
                    if last_tick.elapsed() >= Duration::from_millis(80) {
                        last_tick = std::time::Instant::now();
                        event_cb(AudioEvent::Position {
                            position_secs: pos_secs,
                            duration_secs: dec.duration_secs,
                            is_playing: pipe.is_playing.load(Ordering::Relaxed),
                            is_buffering: false,
                        });
                    }
                }
            }
        }

        if let Some(msg) = abort_error {
            pipe.is_playing.store(false, Ordering::Relaxed);
            active = None;
            event_cb(AudioEvent::Error(msg));
            continue;
        }

        thread::sleep(Duration::from_millis(8));
    }
}

#[inline]
fn catmull_rom(y0: f32, y1: f32, y2: f32, y3: f32, t: f32) -> f32 {
    let t2 = t * t;
    let t3 = t2 * t;
    0.5 * ((2.0 * y1)
        + (-y0 + y2) * t
        + (2.0 * y0 - 5.0 * y1 + 4.0 * y2 - y3) * t2
        + (-y0 + 3.0 * y1 - 3.0 * y2 + y3) * t3)
}

/// Convert arbitrary channel layout to interleaved stereo f32 and resample via
/// 4-tap Catmull-Rom cubic interpolation if sample rates differ.
fn convert_and_resample_to_stereo(
    input: &[f32],
    src_channels: usize,
    src_rate: u32,
    dst_rate: u32,
) -> Vec<f32> {
    let ch = src_channels.max(1);
    let src_frames = input.len() / ch;
    if src_frames == 0 {
        return Vec::new();
    }

    // Fast path: already stereo at matching sample rate (most 48kHz Opus streams on Windows WASAPI)
    if ch == 2 && src_rate == dst_rate {
        return input.to_vec();
    }

    // First normalize to stereo frames
    let mut stereo = Vec::with_capacity(src_frames * 2);
    for f in 0..src_frames {
        let base = f * ch;
        let l = input[base];
        let r = if ch >= 2 { input[base + 1] } else { l };
        stereo.push(l);
        stereo.push(r);
    }

    if src_rate == dst_rate || src_rate == 0 || dst_rate == 0 {
        return stereo;
    }

    let ratio = src_rate as f64 / dst_rate as f64;
    let dst_frames = ((src_frames as f64) / ratio).ceil() as usize;
    let mut out = Vec::with_capacity(dst_frames * 2);
    let last = src_frames.saturating_sub(1);

    for i in 0..dst_frames {
        let src_pos = i as f64 * ratio;
        let idx = (src_pos.floor() as usize).min(last);
        let frac = (src_pos - idx as f64).clamp(0.0, 1.0) as f32;

        let i0 = idx.saturating_sub(1);
        let i1 = idx;
        let i2 = (idx + 1).min(last);
        let i3 = (idx + 2).min(last);

        let l = catmull_rom(
            stereo[i0 * 2],
            stereo[i1 * 2],
            stereo[i2 * 2],
            stereo[i3 * 2],
            frac,
        );
        let r = catmull_rom(
            stereo[i0 * 2 + 1],
            stereo[i1 * 2 + 1],
            stereo[i2 * 2 + 1],
            stereo[i3 * 2 + 1],
            frac,
        );

        out.push(l);
        out.push(r);
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secs_to_time_clamps_negative_and_splits_nanos() {
        assert_eq!(secs_to_time(-5.0).parts(), (0, 0));
        assert_eq!(secs_to_time(12.5).parts(), (12, 500_000_000));
    }

    #[test]
    fn track_ended_emits_only_once_until_rewound() {
        // Still decoding / not at EOF
        assert!(!should_emit_track_ended(false, false, 0));
        // At EOF, but buffered PCM samples have not yet drained below threshold
        assert!(!should_emit_track_ended(true, false, 64));
        assert!(!should_emit_track_ended(true, false, 128));
        // At EOF and queue drained below threshold -> emit TrackEnded once
        assert!(should_emit_track_ended(true, false, 63));
        assert!(should_emit_track_ended(true, false, 0));
        // Already emitted -> stay silent while parked at EOF
        assert!(!should_emit_track_ended(true, true, 0));
        // After rewind (ended_emitted=false, eof_reached=false) and reaching EOF again
        assert!(!should_emit_track_ended(false, false, 0));
        assert!(should_emit_track_ended(true, false, 0));
    }

    #[test]
    fn error_abort_threshold_separates_io_and_corrupt_packets() {
        assert!(!should_abort_on_error(true, 2));
        assert!(should_abort_on_error(true, 3));
        assert!(!should_abort_on_error(false, 15));
        assert!(should_abort_on_error(false, 16));
    }

    #[test]
    fn convert_and_resample_mono_to_stereo_duplicates_channel() {
        let out = convert_and_resample_to_stereo(&[0.25, -0.5], 1, 48_000, 48_000);
        assert_eq!(out, vec![0.25, 0.25, -0.5, -0.5]);
    }

    #[test]
    fn convert_and_resample_44100_to_48000_preserves_length_ratio() {
        let input: Vec<f32> = (0..441)
            .flat_map(|i| {
                let sample = (i as f32 / 441.0).sin();
                [sample, -sample]
            })
            .collect();
        assert_eq!(input.len(), 882);

        let out = convert_and_resample_to_stereo(&input, 2, 44_100, 48_000);
        assert_eq!(out.len() % 2, 0);
        let out_frames = out.len() / 2;
        assert!(
            (478..=482).contains(&out_frames),
            "expected output frames in 478..=482, got {out_frames}"
        );
        assert!(out.iter().all(|s| s.is_finite()));
    }

    #[test]
    fn output_recovery_tracker_enforces_backoff_and_max_attempts() {
        let mut tracker = OutputRecoveryTracker::new();
        let t0 = Instant::now();

        assert!(tracker.can_attempt_at(t0));

        // 1st failure: not exhausted yet, enforces 500ms backoff
        assert!(!tracker.record_failure(t0));
        assert!(!tracker.can_attempt_at(t0 + Duration::from_millis(100)));
        assert!(tracker.can_attempt_at(t0 + Duration::from_millis(500)));

        // Exhaust attempts 2..=4 (still not exhausted)
        for attempt in 2..MAX_OUTPUT_REBUILD_ATTEMPTS {
            let t = t0 + Duration::from_millis(500 * u64::from(attempt));
            assert!(tracker.can_attempt_at(t));
            assert!(!tracker.record_failure(t));
        }

        // 5th failure hits MAX_OUTPUT_REBUILD_ATTEMPTS -> notifies exactly once
        let t_final = t0 + Duration::from_millis(500 * u64::from(MAX_OUTPUT_REBUILD_ATTEMPTS));
        assert!(tracker.can_attempt_at(t_final));
        assert!(tracker.record_failure(t_final));

        // Exhausted: no further attempts even well past backoff, and no duplicate notification
        let t_later = t_final + Duration::from_secs(10);
        assert!(!tracker.can_attempt_at(t_later));
        assert!(!tracker.record_failure(t_later));

        // Reset (e.g., on Load / Play) restores recovery eligibility
        tracker.reset();
        assert!(tracker.can_attempt_at(t_later));
    }

    #[test]
    fn cubic_resampler_preserves_dc_and_smooth_sine_accuracy() {
        // 1. Constant DC signal (0.5, -0.25) resampled 44.1 kHz -> 48 kHz
        let dc_input: Vec<f32> = (0..256).flat_map(|_| [0.5_f32, -0.25_f32]).collect();
        let dc_out = convert_and_resample_to_stereo(&dc_input, 2, 44_100, 48_000);
        assert!(!dc_out.is_empty());
        let (dc_frames, rem) = dc_out.as_chunks::<2>();
        assert!(rem.is_empty());
        for frame in dc_frames {
            assert!(
                (frame[0] - 0.5).abs() < 1e-5,
                "left DC drift: got {}",
                frame[0]
            );
            assert!(
                (frame[1] + 0.25).abs() < 1e-5,
                "right DC drift: got {}",
                frame[1]
            );
        }

        // 2. 1 kHz stereo sine wave (441 frames @ 44.1 kHz -> 48 kHz)
        let sine_input: Vec<f32> = (0..441)
            .flat_map(|i| {
                let sample = (std::f64::consts::TAU * 1_000.0 * i as f64 / 44_100.0).sin() as f32;
                [sample, -sample]
            })
            .collect();
        let sine_out = convert_and_resample_to_stereo(&sine_input, 2, 44_100, 48_000);
        let out_frames = sine_out.len() / 2;
        assert!(out_frames > 16);

        let mut sq_err_sum = 0.0_f64;
        let mut count = 0usize;
        for i in 4..(out_frames - 4) {
            let expected = (std::f64::consts::TAU * 1_000.0 * i as f64 / 48_000.0).sin();
            let err_l = sine_out[i * 2] as f64 - expected;
            let err_r = sine_out[i * 2 + 1] as f64 - (-expected);
            sq_err_sum += err_l * err_l + err_r * err_r;
            count += 2;
        }
        let rms_err = (sq_err_sum / count as f64).sqrt();
        assert!(
            rms_err < 0.002,
            "expected cubic resampler RMS error < 0.002, got {rms_err}"
        );
    }
}
