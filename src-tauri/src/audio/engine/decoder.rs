use super::{SharedAudioPipe, is_generation_current};
use crate::audio::stream_source::HttpRangeMediaSource;
use crate::models::ResolvedAudioStream;
use std::sync::atomic::{AtomicU64, Ordering};
use symphonia::core::codecs::CodecParameters;
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::common::Tier;
use symphonia::core::errors::SeekErrorKind;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, SeekMode, SeekTo, SeekedTo, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::{Time, TimeBase};
use symphonia_opus::OpusDecoder;

pub(super) const END_OF_TRACK_SEEK_MARGIN_SECS: f64 = 0.5;

pub(super) fn secs_to_time(secs: f64) -> Time {
    let clamped = secs.max(0.0);
    let whole = clamped.trunc() as i64;
    let nanos = ((clamped.fract() * 1_000_000_000.0) as u32).min(999_999_999);
    Time::try_new(whole, nanos).unwrap_or_else(|| Time::from(whole.max(0) as u32))
}

pub(super) fn time_to_secs(time: Time) -> f64 {
    let (secs, nanos) = time.parts();
    (secs as f64 + (nanos as f64 / 1_000_000_000.0)).max(0.0)
}

pub(super) fn is_seek_target_at_track_end(target_secs: f64, duration_secs: f64) -> bool {
    duration_secs.is_finite()
        && target_secs.is_finite()
        && duration_secs > 1.0
        && target_secs >= (duration_secs - END_OF_TRACK_SEEK_MARGIN_SECS).max(0.0)
}

pub(super) fn is_symphonia_out_of_range(err: &symphonia::core::errors::Error) -> bool {
    matches!(
        err,
        symphonia::core::errors::Error::SeekError(SeekErrorKind::OutOfRange)
    )
}

pub(super) fn seeked_timestamp_to_secs(
    seeked: SeekedTo,
    time_base: Option<TimeBase>,
    fallback_secs: f64,
) -> f64 {
    time_base
        .and_then(|tb| tb.calc_time(seeked.actual_ts))
        .map(time_to_secs)
        .filter(|secs| secs.is_finite())
        .unwrap_or_else(|| fallback_secs.max(0.0))
}

pub(super) fn build_codec_registry() -> CodecRegistry {
    let mut registry = CodecRegistry::new();
    symphonia::default::register_enabled_codecs(&mut registry);
    registry.register_audio_decoder_at_tier::<OpusDecoder>(Tier::Fallback);
    registry
}

pub(super) const CORRUPT_CACHE_ERROR: &str =
    "Cached audio file was unreadable and removed — play again to re-stream";

pub(super) struct DecoderContext<'a> {
    pub(super) http: &'a reqwest::Client,
    pub(super) runtime: &'a tokio::runtime::Handle,
    pub(super) codec_registry: &'a CodecRegistry,
    pub(super) latest_generation: &'a AtomicU64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum OpenSeekPolicy {
    /// Initial track load / cold resume: tolerate an unseekable `start_secs` by starting from 0.0.
    FallbackToStart,
    /// Explicit seek / SponsorBlock skip reopen: never silently rewind a non-zero seek to 0.0.
    Strict,
}

#[derive(Debug)]
pub(super) enum OpenDecoderError {
    OutOfRange,
    Failed(String),
}

impl OpenDecoderError {
    pub(super) fn into_message(self) -> String {
        match self {
            Self::OutOfRange => "Seek target is past the end of the audio stream".into(),
            Self::Failed(msg) => msg,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum SeekOutcome {
    Seeked(f64),
    ReachedEnd,
}

pub(super) struct ActiveDecoder {
    pub(super) generation: u64,
    pub(super) stream: ResolvedAudioStream,
    pub(super) local_path: Option<std::path::PathBuf>,
    pub(super) format: Box<dyn symphonia::core::formats::FormatReader>,
    pub(super) decoder: Box<dyn symphonia::core::codecs::audio::AudioDecoder>,
    pub(super) track_id: u32,
    pub(super) time_base: Option<TimeBase>,
    pub(super) src_rate: u32,
    pub(super) src_channels: usize,
    pub(super) duration_secs: f64,
    pub(super) base_position_secs: f64,
    pub(super) eof_reached: bool,
    pub(super) ended_emitted: bool,
    pub(super) consecutive_errors: u32,
}

pub(super) fn open_active_decoder(
    ctx: &DecoderContext<'_>,
    generation: u64,
    stream: ResolvedAudioStream,
    local_path: Option<std::path::PathBuf>,
    start_secs: f64,
    remove_corrupt_cache: bool,
    seek_policy: OpenSeekPolicy,
) -> Result<ActiveDecoder, OpenDecoderError> {
    if !is_generation_current(ctx.latest_generation, generation) {
        return Err(OpenDecoderError::Failed(
            "Playback generation superseded".into(),
        ));
    }

    let mut used_local_file = false;
    let source_res: Result<Box<dyn MediaSource>, std::io::Error> = match &local_path {
        Some(path) => match std::fs::File::open(path) {
            Ok(file) => {
                used_local_file = true;
                Ok(Box::new(file))
            }
            Err(file_err) => {
                tracing::warn!(
                    "Failed to open cached audio file {}: {file_err}",
                    path.display()
                );
                if remove_corrupt_cache {
                    let _ = std::fs::remove_file(path);
                }
                if !stream.url.is_empty() {
                    HttpRangeMediaSource::open(
                        stream.url.clone(),
                        stream.content_length,
                        stream.user_agent.clone(),
                        ctx.http.clone(),
                        ctx.runtime.clone(),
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
            ctx.http.clone(),
            ctx.runtime.clone(),
        )
        .map(|s| Box::new(s) as Box<dyn MediaSource>),
    };

    let source = source_res.map_err(|e| {
        let msg = if local_path.is_some() && stream.url.is_empty() {
            if remove_corrupt_cache {
                CORRUPT_CACHE_ERROR.into()
            } else {
                format!("Failed to reopen cached audio file: {e}")
            }
        } else {
            format!("Failed to open audio stream: {e}")
        };
        OpenDecoderError::Failed(msg)
    })?;

    if !is_generation_current(ctx.latest_generation, generation) {
        drop(source);
        return Err(OpenDecoderError::Failed(
            "Playback generation superseded".into(),
        ));
    }

    let mss = MediaSourceStream::new(source, MediaSourceStreamOptions::default());
    let mut hint = Hint::new();
    if stream.mime_type.contains("webm") {
        hint.with_extension("webm");
    } else if stream.mime_type.contains("mp4") {
        hint.with_extension("m4a");
    }

    let mut format = match symphonia::default::get_probe().probe(
        &hint,
        mss,
        FormatOptions::default(),
        MetadataOptions::default(),
    ) {
        Ok(format) => format,
        Err(e) => {
            // `probe` consumed and dropped `mss`, so the file handle is closed.
            if remove_corrupt_cache
                && used_local_file
                && let Some(ref path) = local_path
            {
                tracing::warn!(
                    "Removing unreadable cached audio file {} after probe error: {e}",
                    path.display()
                );
                let _ = std::fs::remove_file(path);
            }
            return Err(OpenDecoderError::Failed(
                if remove_corrupt_cache && used_local_file && stream.url.is_empty() {
                    CORRUPT_CACHE_ERROR.into()
                } else {
                    format!("Failed to probe audio container: {e}")
                },
            ));
        }
    };

    if !is_generation_current(ctx.latest_generation, generation) {
        drop(format);
        return Err(OpenDecoderError::Failed(
            "Playback generation superseded".into(),
        ));
    }

    let track_info = format.first_track(TrackType::Audio).and_then(|t| {
        if let Some(CodecParameters::Audio(ap)) = &t.codec_params {
            let dur = t
                .num_frames
                .zip(t.time_base)
                .map(|(f, tb)| f as f64 * (tb.numer.get() as f64 / tb.denom.get() as f64))
                .unwrap_or(0.0);
            Some((t.id, t.time_base, ap.clone(), dur))
        } else {
            None
        }
    });

    let (track_id, time_base, audio_params, probed_dur) = match track_info {
        Some(info) => info,
        None => {
            // Drop FormatReader first so Windows releases the file handle before unlink.
            drop(format);
            if remove_corrupt_cache
                && used_local_file
                && let Some(ref path) = local_path
            {
                tracing::warn!(
                    "Removing cached audio file {} with no decodable audio track",
                    path.display()
                );
                let _ = std::fs::remove_file(path);
            }
            return Err(OpenDecoderError::Failed(
                if remove_corrupt_cache && used_local_file && stream.url.is_empty() {
                    CORRUPT_CACHE_ERROR.into()
                } else {
                    "No decodable audio track in stream".into()
                },
            ));
        }
    };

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

    let mut decoder = match ctx
        .codec_registry
        .make_audio_decoder(&audio_params, &AudioDecoderOptions::default())
    {
        Ok(decoder) => decoder,
        Err(e) => {
            // Drop FormatReader first so Windows releases the file handle before unlink.
            drop(format);
            if remove_corrupt_cache
                && used_local_file
                && let Some(ref path) = local_path
            {
                tracing::warn!(
                    "Removing unreadable cached audio file {} after codec init error ({}): {e}",
                    path.display(),
                    stream.info.codec
                );
                let _ = std::fs::remove_file(path);
            }
            return Err(OpenDecoderError::Failed(
                if remove_corrupt_cache && used_local_file && stream.url.is_empty() {
                    CORRUPT_CACHE_ERROR.into()
                } else {
                    format!("Audio codec init failed ({}): {e}", stream.info.codec)
                },
            ));
        }
    };

    if !is_generation_current(ctx.latest_generation, generation) {
        drop(decoder);
        drop(format);
        return Err(OpenDecoderError::Failed(
            "Playback generation superseded".into(),
        ));
    }

    let clamped_start = start_secs.max(0.0);
    let mut actual_start = 0.0;
    if clamped_start > 0.25 {
        let seek_time = secs_to_time(clamped_start);
        match format.seek(
            SeekMode::Coarse,
            SeekTo::Time {
                time: seek_time,
                track_id: Some(track_id),
            },
        ) {
            Ok(seeked) => {
                decoder.reset();
                actual_start = seeked_timestamp_to_secs(seeked, time_base, clamped_start);
            }
            Err(err) => match seek_policy {
                OpenSeekPolicy::FallbackToStart => {
                    tracing::debug!(
                        "Initial open seek to {clamped_start:.2}s failed ({err}); starting from 0.0s"
                    );
                }
                OpenSeekPolicy::Strict => {
                    drop(decoder);
                    drop(format);
                    if is_symphonia_out_of_range(&err) {
                        return Err(OpenDecoderError::OutOfRange);
                    }
                    return Err(OpenDecoderError::Failed(format!(
                        "Failed to seek reopened audio stream to {clamped_start:.2}s: {err}"
                    )));
                }
            },
        }
    }

    if !is_generation_current(ctx.latest_generation, generation) {
        drop(decoder);
        drop(format);
        return Err(OpenDecoderError::Failed(
            "Playback generation superseded".into(),
        ));
    }

    let effective_local_path = if used_local_file { local_path } else { None };

    Ok(ActiveDecoder {
        generation,
        stream,
        local_path: effective_local_path,
        format,
        decoder,
        track_id,
        time_base,
        src_rate,
        src_channels,
        duration_secs,
        base_position_secs: actual_start,
        eof_reached: false,
        ended_emitted: false,
        consecutive_errors: 0,
    })
}

pub(super) fn seek_or_reopen_active_decoder(
    ctx: &DecoderContext<'_>,
    active: &mut Option<ActiveDecoder>,
    pipe: &SharedAudioPipe,
    target_secs: f64,
) -> Result<SeekOutcome, String> {
    let clamped = target_secs.max(0.0);
    let seek_err = {
        let Some(dec) = active.as_mut() else {
            return Err("No active audio decoder".into());
        };
        if is_seek_target_at_track_end(clamped, dec.duration_secs) {
            dec.decoder.reset();
            dec.base_position_secs = dec.duration_secs;
            dec.eof_reached = true;
            dec.consecutive_errors = 0;
            pipe.pcm.clear_from_producer();
            pipe.samples_played.store(0, Ordering::Relaxed);
            return Ok(SeekOutcome::ReachedEnd);
        }
        match dec.format.seek(
            SeekMode::Coarse,
            SeekTo::Time {
                time: secs_to_time(clamped),
                track_id: Some(dec.track_id),
            },
        ) {
            Ok(seeked) => {
                let actual_pos = seeked_timestamp_to_secs(seeked, dec.time_base, clamped);
                dec.decoder.reset();
                dec.base_position_secs = actual_pos;
                dec.eof_reached = false;
                dec.ended_emitted = false;
                dec.consecutive_errors = 0;
                pipe.pcm.clear_from_producer();
                pipe.samples_played.store(0, Ordering::Relaxed);
                return Ok(SeekOutcome::Seeked(actual_pos));
            }
            Err(e) if is_symphonia_out_of_range(&e) && !dec.eof_reached && clamped > 0.25 => {
                dec.decoder.reset();
                dec.base_position_secs = dec.duration_secs;
                dec.eof_reached = true;
                dec.consecutive_errors = 0;
                pipe.pcm.clear_from_producer();
                pipe.samples_played.store(0, Ordering::Relaxed);
                return Ok(SeekOutcome::ReachedEnd);
            }
            Err(e) => e,
        }
    };

    tracing::debug!("In-place seek to {clamped:.2}s failed ({seek_err}); reopening audio stream");

    let (generation, stream, local_path) = {
        let Some(dec) = active.as_ref() else {
            return Err("No active audio decoder".into());
        };
        (dec.generation, dec.stream.clone(), dec.local_path.clone())
    };

    // Drop old decoder first so Windows file handles / HTTP streams are released before reopening.
    *active = None;

    let reopened = match open_active_decoder(
        ctx,
        generation,
        stream,
        local_path,
        clamped,
        false,
        OpenSeekPolicy::Strict,
    ) {
        Ok(dec) => dec,
        Err(OpenDecoderError::OutOfRange) if clamped > 0.25 => {
            pipe.pcm.clear_from_producer();
            pipe.samples_played.store(0, Ordering::Relaxed);
            return Ok(SeekOutcome::ReachedEnd);
        }
        Err(err) => return Err(err.into_message()),
    };
    if !is_generation_current(ctx.latest_generation, generation) {
        drop(reopened);
        pipe.clear_playback_state();
        return Err("Playback generation superseded".into());
    }

    let actual_start = reopened.base_position_secs;
    *active = Some(reopened);
    pipe.pcm.clear_from_producer();
    pipe.samples_played.store(0, Ordering::Relaxed);
    Ok(SeekOutcome::Seeked(actual_start))
}
