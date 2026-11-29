use crate::audio::dsp::equalizer::EqualizerDsp;
use crate::audio::stream_source::HttpRangeMediaSource;
use crate::config::EqualizerConfig;
use crate::models::{ResolvedAudioStream, SponsorSegment, SponsorSkipEvent};
use crate::plugins::precise_volume::volume_percent_to_gain;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use parking_lot::Mutex;
use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;
use symphonia::core::codecs::CodecParameters;
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::common::Tier;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, SeekMode, SeekTo, TrackType};
use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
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

#[derive(Debug, Clone)]
pub enum AudioCommand {
    Load {
        stream: ResolvedAudioStream,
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
    output_sample_rate: u32,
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

fn run_audio_thread(
    http: reqwest::Client,
    runtime: tokio::runtime::Handle,
    mut eq_cfg: EqualizerConfig,
    initial_volume: f32,
    initial_exp: bool,
    cmd_rx: mpsc::Receiver<AudioCommand>,
    event_cb: impl Fn(AudioEvent) + Send + 'static,
) {
    let host = cpal::default_host();
    let device = match host.default_output_device() {
        Some(d) => d,
        None => {
            event_cb(AudioEvent::Error(
                "No default audio output device found".into(),
            ));
            return;
        }
    };

    let supported_cfg = match device.default_output_config() {
        Ok(c) => c,
        Err(e) => {
            event_cb(AudioEvent::Error(format!(
                "Failed to query audio output config: {e}"
            )));
            return;
        }
    };

    let out_sample_rate = supported_cfg.sample_rate();
    let out_channels = supported_cfg.channels() as usize;

    let pipe = Arc::new(SharedAudioPipe {
        pcm_queue: Mutex::new(VecDeque::with_capacity(MAX_PCM_BUFFER_SAMPLES)),
        eq: Mutex::new(EqualizerDsp::new(out_sample_rate as f64, &eq_cfg)),
        is_playing: AtomicBool::new(false),
        target_gain_bits: AtomicU64::new(
            (volume_percent_to_gain(initial_volume, initial_exp) as f64).to_bits(),
        ),
        samples_played: AtomicU64::new(0),
        output_sample_rate: out_sample_rate,
    });

    let pipe_cb = Arc::clone(&pipe);
    let smooth_vol_alpha = 1.0 - (-1.0 / (0.012 * out_sample_rate as f64)).exp();
    let mut current_gain = pipe_cb.target_gain();

    let stream_config: cpal::StreamConfig = supported_cfg.into();
    let _output_stream = match device.build_output_stream(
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
        |err| {
            tracing::error!("CPAL audio output error: {err}");
        },
        None,
    ) {
        Ok(s) => {
            let _ = s.play();
            s
        }
        Err(e) => {
            event_cb(AudioEvent::Error(format!(
                "Failed to start Windows audio output: {e}"
            )));
            return;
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
                    start_secs,
                    auto_play,
                } => {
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

                    match HttpRangeMediaSource::open(
                        stream.url.clone(),
                        stream.content_length,
                        stream.user_agent.clone(),
                        http.clone(),
                        runtime.clone(),
                    ) {
                        Ok(source) => {
                            let mss = MediaSourceStream::new(
                                Box::new(source),
                                MediaSourceStreamOptions::default(),
                            );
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
                                                Err(e) => event_cb(AudioEvent::Error(format!(
                                                    "Audio codec init failed ({}): {e}",
                                                    stream.info.codec
                                                ))),
                                            }
                                        }
                                        None => event_cb(AudioEvent::Error(
                                            "No decodable audio track in stream".into(),
                                        )),
                                    }
                                }
                                Err(e) => event_cb(AudioEvent::Error(format!(
                                    "Failed to probe audio container: {e}"
                                ))),
                            }
                        }
                        Err(e) => event_cb(AudioEvent::Error(format!(
                            "Failed to open audio stream: {e}"
                        ))),
                    }
                }
                AudioCommand::Play => {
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
                                            pipe.output_sample_rate,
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
                    let pos_secs = dec.base_position_secs
                        + (played_frames as f64 / pipe.output_sample_rate as f64);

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

/// Convert arbitrary channel layout to interleaved stereo f32 and linearly resample if rates differ.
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

    for i in 0..dst_frames {
        let src_pos = i as f64 * ratio;
        let idx = (src_pos.floor() as usize).min(src_frames.saturating_sub(1));
        let next = (idx + 1).min(src_frames.saturating_sub(1));
        let frac = (src_pos - idx as f64) as f32;

        let l0 = stereo[idx * 2];
        let r0 = stereo[idx * 2 + 1];
        let l1 = stereo[next * 2];
        let r1 = stereo[next * 2 + 1];

        out.push(l0 + (l1 - l0) * frac);
        out.push(r0 + (r1 - r0) * frac);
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
}
