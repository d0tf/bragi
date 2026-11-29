use crate::models::{LyricLine, LyricWord};

/// Parse standard LRC and Enhanced LRC (with `<mm:ss.xx>` word timestamps and `[offset:ms]`).
pub fn parse_lrc(raw: &str, song_duration_ms: Option<u64>) -> Vec<LyricLine> {
    let mut offset_ms: i64 = 0;
    let mut lines: Vec<LyricLine> = Vec::new();

    for raw_line in raw.lines() {
        let mut line = raw_line.trim();
        if !line.starts_with('[') {
            continue;
        }

        let mut timestamps: Vec<u64> = Vec::new();
        while let Some((ms, rest)) = strip_leading_bracket_timestamp(line) {
            timestamps.push(ms);
            line = rest;
        }

        if timestamps.is_empty() {
            // Check for [offset:±ms] metadata tag
            if let Some(inner) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                if let Some((tag, val)) = inner.split_once(':') {
                    if tag.trim().eq_ignore_ascii_case("offset") {
                        if let Ok(parsed) = val.trim().parse::<i64>() {
                            offset_ms = parsed;
                        }
                    }
                }
            }
            continue;
        }

        let content = line.trim();
        let (clean_text, words) = parse_word_timestamps(content);

        for ts in timestamps {
            lines.push(LyricLine {
                time_ms: ts,
                duration_ms: 0,
                text: clean_text.clone(),
                words: words.clone(),
                romanized: None,
            });
        }
    }

    lines.sort_by_key(|l| l.time_ms);

    // Apply offset and compute line durations + word end timestamps
    for line in &mut lines {
        let shifted = (line.time_ms as i64 + offset_ms).max(0) as u64;
        line.time_ms = shifted;
        for w in &mut line.words {
            w.time_ms = (w.time_ms as i64 + offset_ms).max(0) as u64;
        }
    }

    let len = lines.len();
    for i in 0..len {
        let next_start = if i + 1 < len {
            lines[i + 1].time_ms
        } else {
            song_duration_ms
                .filter(|&d| d > lines[i].time_ms)
                .unwrap_or(lines[i].time_ms + 5000)
        };
        let duration = next_start.saturating_sub(lines[i].time_ms);
        lines[i].duration_ms = duration;

        // Fill word end_ms
        let wlen = lines[i].words.len();
        for wi in 0..wlen {
            let word_end = if wi + 1 < wlen {
                lines[i].words[wi + 1].time_ms
            } else {
                next_start
            };
            lines[i].words[wi].end_ms = word_end.max(lines[i].words[wi].time_ms + 80);
        }
    }

    lines
}

fn strip_leading_bracket_timestamp(input: &str) -> Option<(u64, &str)> {
    let rest = input.strip_prefix('[')?;
    let end_idx = rest.find(']')?;
    let inside = &rest[..end_idx];
    let ms = parse_timestamp_str(inside)?;
    Some((ms, &rest[end_idx + 1..]))
}

fn parse_timestamp_str(s: &str) -> Option<u64> {
    let (min_str, sec_part) = s.split_once(':')?;
    let minutes: u64 = min_str.trim().parse().ok()?;
    let (sec_str, frac_str) = match sec_part
        .split_once('.')
        .or_else(|| sec_part.split_once(':'))
    {
        Some((a, b)) => (a, b),
        None => (sec_part, "0"),
    };
    let seconds: u64 = sec_str.trim().parse().ok()?;
    let frac_trimmed = frac_str.trim();
    if !frac_trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let millis: u64 = match frac_trimmed.len() {
        0 => 0,
        1 => frac_trimmed.parse::<u64>().ok()? * 100,
        2 => frac_trimmed.parse::<u64>().ok()? * 10,
        _ => frac_trimmed[..3].parse::<u64>().ok()?,
    };
    minutes
        .checked_mul(60_000)?
        .checked_add(seconds.checked_mul(1_000)?)?
        .checked_add(millis)
}

fn parse_word_timestamps(content: &str) -> (String, Vec<LyricWord>) {
    if !content.contains('<') {
        return (content.to_string(), Vec::new());
    }

    let mut words = Vec::new();
    let mut cursor = content;

    while let Some(start) = cursor.find('<') {
        let after_lt = &cursor[start + 1..];
        let Some(end) = after_lt.find('>') else {
            break;
        };
        let ts_str = &after_lt[..end];
        let Some(ms) = parse_timestamp_str(ts_str) else {
            cursor = &after_lt[end + 1..];
            continue;
        };
        let after_gt = &after_lt[end + 1..];
        let next_lt = after_gt.find('<').unwrap_or(after_gt.len());
        let word_chunk = after_gt[..next_lt].trim();
        if !word_chunk.is_empty() {
            words.push(LyricWord {
                time_ms: ms,
                end_ms: ms,
                word: word_chunk.to_string(),
            });
        }
        cursor = &after_gt[next_lt..];
    }

    if words.is_empty() {
        (content.to_string(), Vec::new())
    } else {
        let text = words
            .iter()
            .map(|w| w.word.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        (text, words)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_standard_and_multi_timestamp_lrc() {
        let raw = "[offset:100]\n[00:10.50][00:30.00]Chorus line\n[00:15.25]Next line";
        let lines = parse_lrc(raw, Some(60_000));
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].time_ms, 10_600);
        assert_eq!(lines[0].text, "Chorus line");
        assert_eq!(lines[1].time_ms, 15_350);
        assert_eq!(lines[2].time_ms, 30_100);
    }

    #[test]
    fn parses_enhanced_word_karaoke_lrc() {
        let raw = "[00:05.00]<00:05.00>Hello <00:05.45>Nordic <00:06.10>world\n[00:08.00]End";
        let lines = parse_lrc(raw, Some(12_000));
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].text, "Hello Nordic world");
        assert_eq!(lines[0].words.len(), 3);
        assert_eq!(lines[0].words[0].time_ms, 5000);
        assert_eq!(lines[0].words[0].end_ms, 5450);
        assert_eq!(lines[0].words[2].word, "world");
        assert_eq!(lines[0].words[2].end_ms, 8000);
    }

    #[test]
    fn handles_multibyte_utf8_and_malformed_timestamps_without_panicking() {
        let raw = "[00:10.🎵5]Bad frac\n[00:10.1234]Four digits\n[999999999999999999:00.00]Overflow\n[00:12.34]Valid line";
        let lines = parse_lrc(raw, Some(60_000));
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].time_ms, 10_123);
        assert_eq!(lines[0].text, "Four digits");
        assert_eq!(lines[1].time_ms, 12_340);
        assert_eq!(lines[1].text, "Valid line");
    }
}
