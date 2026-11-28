use crate::config::DoNotTrackConfig;
use crate::models::LyricsResult;
use crate::plugins::do_not_track::DoNotTrackGuard;
use reqwest::Client;
use serde_json::Value;
use std::time::Duration;

const TRANSLATE_RM_URL: &str = "https://translate.googleapis.com/translate_a/single";
const MAX_CHUNK_CHARS: usize = 1350;

/// Returns true if `text` contains non-Latin script characters that benefit from romanization
/// (Japanese Kana/Kanji, CJK Ideographs, Korean Hangul, Cyrillic, Greek, Thai, Arabic, Devanagari).
pub fn needs_romanization(text: &str) -> bool {
    text.chars().any(is_non_latin_script_char)
}

fn is_non_latin_script_char(ch: char) -> bool {
    let c = ch as u32;
    matches!(
        c,
        0x0370..=0x03FF // Greek
            | 0x0400..=0x052F // Cyrillic
            | 0x0600..=0x06FF // Arabic
            | 0x0900..=0x097F // Devanagari
            | 0x0E00..=0x0E7F // Thai
            | 0x1100..=0x11FF // Hangul Jamo
            | 0x3040..=0x309F // Hiragana
            | 0x30A0..=0x30FF // Katakana
            | 0x3130..=0x318F // Hangul Compatibility Jamo
            | 0x3400..=0x4DBF // CJK Extension A
            | 0x4E00..=0x9FFF // CJK Unified Ideographs
            | 0xAC00..=0xD7AF // Hangul Syllables
            | 0xF900..=0xFAFF // CJK Compatibility Ideographs
            | 0xFF66..=0xFF9F // Halfwidth Katakana
    )
}

/// Post-process a fetched `LyricsResult` (from LRCLIB or YouTube Music) to attach
/// contextual romanization (`Romaji`, Revised Romanization, Pinyin, etc.) with pure-Rust offline fallback.
pub async fn romanize_lyrics_result(
    http: &Client,
    result: &mut LyricsResult,
    dnt_cfg: &DoNotTrackConfig,
    dnt_guard: &DoNotTrackGuard,
) {
    if result.instrumental {
        return;
    }

    if !result.lines.is_empty() {
        let targets: Vec<(usize, String)> = result
            .lines
            .iter()
            .enumerate()
            .filter(|(_, line)| needs_romanization(&line.text))
            .map(|(idx, line)| (idx, line.text.clone()))
            .collect();

        if targets.is_empty() {
            return;
        }

        let texts: Vec<String> = targets.iter().map(|(_, t)| t.clone()).collect();
        let romanized = romanize_lines_batch(http, &texts, dnt_cfg, dnt_guard).await;

        for ((line_idx, orig), rom) in targets.into_iter().zip(romanized.into_iter()) {
            let trimmed = rom.trim();
            if !trimmed.is_empty() && trimmed != orig.trim() {
                result.lines[line_idx].romanized = Some(trimmed.to_string());
            }
        }
    } else if let Some(ref plain) = result.plain_text {
        if !needs_romanization(plain) {
            return;
        }
        let raw_lines: Vec<String> = plain.lines().map(|l| l.to_string()).collect();
        let targets: Vec<(usize, String)> = raw_lines
            .iter()
            .enumerate()
            .filter(|(_, l)| needs_romanization(l))
            .map(|(i, l)| (i, l.clone()))
            .collect();

        if targets.is_empty() {
            return;
        }

        let texts: Vec<String> = targets.iter().map(|(_, t)| t.clone()).collect();
        let romanized = romanize_lines_batch(http, &texts, dnt_cfg, dnt_guard).await;

        let mut out_lines = vec![String::new(); raw_lines.len()];
        for ((idx, orig), rom) in targets.into_iter().zip(romanized.into_iter()) {
            let trimmed = rom.trim();
            if !trimmed.is_empty() && trimmed != orig.trim() {
                out_lines[idx] = trimmed.to_string();
            }
        }
        if out_lines.iter().any(|l| !l.is_empty()) {
            result.romanized_plain_text = Some(out_lines.join("\n"));
        }
    }
}

async fn romanize_lines_batch(
    http: &Client,
    lines: &[String],
    dnt_cfg: &DoNotTrackConfig,
    dnt_guard: &DoNotTrackGuard,
) -> Vec<String> {
    let mut results = Vec::with_capacity(lines.len());
    let mut cursor = 0;

    while cursor < lines.len() {
        let mut end = cursor;
        let mut char_count = 0usize;
        while end < lines.len() {
            let next_len = lines[end].chars().count() + 1;
            if end > cursor && char_count + next_len > MAX_CHUNK_CHARS {
                break;
            }
            char_count += next_len;
            end += 1;
        }

        let chunk = &lines[cursor..end];
        match fetch_contextual_romanization(http, chunk, dnt_cfg, dnt_guard).await {
            Some(rom_chunk) if rom_chunk.len() == chunk.len() => {
                for (orig, rom) in chunk.iter().zip(rom_chunk.into_iter()) {
                    if rom.trim().is_empty() || needs_romanization(&rom) {
                        results.push(romanize_offline(orig));
                    } else {
                        results.push(rom);
                    }
                }
            }
            _ => {
                for orig in chunk {
                    results.push(romanize_offline(orig));
                }
            }
        }

        cursor = end;
    }

    results
}

async fn fetch_contextual_romanization(
    http: &Client,
    chunk: &[String],
    dnt_cfg: &DoNotTrackConfig,
    dnt_guard: &DoNotTrackGuard,
) -> Option<Vec<String>> {
    let joined = chunk.join("\n");
    let headers = dnt_guard.privacy_headers(dnt_cfg);

    let resp = http
        .get(TRANSLATE_RM_URL)
        .headers(headers)
        .query(&[
            ("client", "gtx"),
            ("sl", "auto"),
            ("tl", "en"),
            ("dt", "rm"),
            ("q", joined.as_str()),
        ])
        .timeout(Duration::from_secs(6))
        .send()
        .await
        .ok()?;

    if !resp.status().is_success() {
        return None;
    }

    let val: Value = resp.json().await.ok()?;
    parse_translate_rm_response(&val, chunk.len())
}

/// Extract line-aligned romanization strings from a `translate_a/single?dt=rm` JSON array.
pub fn parse_translate_rm_response(val: &Value, expected_lines: usize) -> Option<Vec<String>> {
    let segments = val.get(0)?.as_array()?;
    let mut joined = String::new();
    for seg in segments {
        if let Some(rm) = seg.get(3).and_then(|v| v.as_str()) {
            joined.push_str(rm);
        }
    }
    if joined.trim().is_empty() {
        return None;
    }
    let split: Vec<String> = joined.lines().map(|l| l.trim().to_string()).collect();
    if split.len() == expected_lines {
        Some(split)
    } else {
        None
    }
}

/// Deterministic zero-dependency offline romanizer for Korean Hangul, Japanese Hiragana/Katakana,
/// and Cyrillic (used automatically if offline or if contextual transliteration is unavailable).
pub fn romanize_offline(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len() * 2);
    let mut i = 0;

    while i < chars.len() {
        let ch = chars[i];

        // Korean Hangul syllable block (U+AC00..=U+D7A3) -> Revised Romanization
        if ('\u{AC00}'..='\u{D7A3}').contains(&ch) {
            out.push_str(&romanize_hangul_syllable(ch));
            i += 1;
            continue;
        }

        // Japanese small tsu gemination (っ / ッ)
        if ch == 'っ' || ch == 'ッ' {
            if let Some(&next) = chars.get(i + 1) {
                if let Some(next_rom) = kana_single_romaji(next) {
                    if let Some(first_c) = next_rom.chars().next() {
                        if first_c.is_ascii_alphabetic() {
                            out.push(if first_c == 'c' { 't' } else { first_c });
                        }
                    }
                }
            }
            i += 1;
            continue;
        }

        // Japanese katakana prolonged sound mark (ー)
        if ch == 'ー' {
            if let Some(last_v) = out.chars().last() {
                if matches!(last_v, 'a' | 'i' | 'u' | 'e' | 'o') {
                    out.push(last_v);
                }
            }
            i += 1;
            continue;
        }

        // Japanese Kana digraphs (きゃ, しゅ, ちょ, etc.)
        if let Some(&next) = chars.get(i + 1) {
            if let Some(di) = kana_digraph_romaji(ch, next) {
                out.push_str(di);
                i += 2;
                continue;
            }
        }

        // Japanese single Kana
        if let Some(rom) = kana_single_romaji(ch) {
            out.push_str(rom);
            i += 1;
            continue;
        }

        // Cyrillic -> Latin
        if let Some(cyr) = cyrillic_romaji(ch) {
            out.push_str(cyr);
            i += 1;
            continue;
        }

        out.push(ch);
        i += 1;
    }

    out
}

fn romanize_hangul_syllable(ch: char) -> String {
    const INITIALS: [&str; 19] = [
        "g", "kk", "n", "d", "tt", "r", "m", "b", "pp", "s", "ss", "", "j", "jj", "ch", "k", "t",
        "p", "h",
    ];
    const MEDIALS: [&str; 21] = [
        "a", "ae", "ya", "yae", "eo", "e", "yeo", "ye", "o", "wa", "wae", "oe", "yo", "u", "wo",
        "we", "wi", "yu", "eu", "ui", "i",
    ];
    const FINALS: [&str; 28] = [
        "", "k", "k", "k", "n", "n", "n", "t", "l", "k", "m", "l", "l", "l", "l", "l", "m", "p",
        "p", "t", "t", "ng", "t", "t", "k", "t", "p", "t",
    ];

    let idx = (ch as u32) - 0xAC00;
    let initial = (idx / 588) as usize;
    let medial = ((idx % 588) / 28) as usize;
    let final_c = (idx % 28) as usize;

    format!("{}{}{}", INITIALS[initial], MEDIALS[medial], FINALS[final_c])
}

fn to_hiragana(ch: char) -> char {
    let c = ch as u32;
    if (0x30A1..=0x30F6).contains(&c) {
        char::from_u32(c - 0x60).unwrap_or(ch)
    } else {
        ch
    }
}

fn kana_digraph_romaji(a: char, b: char) -> Option<&'static str> {
    match (to_hiragana(a), to_hiragana(b)) {
        ('き', 'ゃ') => Some("kya"),
        ('き', 'ゅ') => Some("kyu"),
        ('き', 'ょ') => Some("kyo"),
        ('し', 'ゃ') => Some("sha"),
        ('し', 'ゅ') => Some("shu"),
        ('し', 'ょ') => Some("sho"),
        ('ち', 'ゃ') => Some("cha"),
        ('ち', 'ゅ') => Some("chu"),
        ('ち', 'ょ') => Some("cho"),
        ('に', 'ゃ') => Some("nya"),
        ('に', 'ゅ') => Some("nyu"),
        ('に', 'ょ') => Some("nyo"),
        ('ひ', 'ゃ') => Some("hya"),
        ('ひ', 'ゅ') => Some("hyu"),
        ('ひ', 'ょ') => Some("hyo"),
        ('み', 'ゃ') => Some("mya"),
        ('み', 'ゅ') => Some("myu"),
        ('み', 'ょ') => Some("myo"),
        ('り', 'ゃ') => Some("rya"),
        ('り', 'ゅ') => Some("ryu"),
        ('り', 'ょ') => Some("ryo"),
        ('ぎ', 'ゃ') => Some("gya"),
        ('ぎ', 'ゅ') => Some("gyu"),
        ('ぎ', 'ょ') => Some("gyo"),
        ('じ', 'ゃ') => Some("ja"),
        ('じ', 'ゅ') => Some("ju"),
        ('じ', 'ょ') => Some("jo"),
        ('び', 'ゃ') => Some("bya"),
        ('び', 'ゅ') => Some("byu"),
        ('び', 'ょ') => Some("byo"),
        ('ぴ', 'ゃ') => Some("pya"),
        ('ぴ', 'ゅ') => Some("pyu"),
        ('ぴ', 'ょ') => Some("pyo"),
        ('ふ', 'ぁ') => Some("fa"),
        ('ふ', 'ぃ') => Some("fi"),
        ('ふ', 'ぇ') => Some("fe"),
        ('ふ', 'ぉ') => Some("fo"),
        ('て', 'ぃ') => Some("ti"),
        ('で', 'ぃ') => Some("di"),
        ('う', 'ぃ') => Some("wi"),
        ('う', 'ぇ') => Some("we"),
        ('う', 'ぉ') => Some("wo"),
        _ => None,
    }
}

fn kana_single_romaji(ch: char) -> Option<&'static str> {
    match to_hiragana(ch) {
        'あ' | 'ぁ' => Some("a"),
        'い' | 'ぃ' => Some("i"),
        'う' | 'ぅ' => Some("u"),
        'え' | 'ぇ' => Some("e"),
        'お' | 'ぉ' => Some("o"),
        'か' => Some("ka"),
        'き' => Some("ki"),
        'く' => Some("ku"),
        'け' => Some("ke"),
        'こ' => Some("ko"),
        'さ' => Some("sa"),
        'し' => Some("shi"),
        'す' => Some("su"),
        'せ' => Some("se"),
        'そ' => Some("so"),
        'た' => Some("ta"),
        'ち' => Some("chi"),
        'つ' => Some("tsu"),
        'て' => Some("te"),
        'と' => Some("to"),
        'な' => Some("na"),
        'に' => Some("ni"),
        'ぬ' => Some("nu"),
        'ね' => Some("ne"),
        'の' => Some("no"),
        'は' => Some("ha"),
        'ひ' => Some("hi"),
        'ふ' => Some("fu"),
        'へ' => Some("he"),
        'ほ' => Some("ho"),
        'ま' => Some("ma"),
        'み' => Some("mi"),
        'む' => Some("mu"),
        'め' => Some("me"),
        'も' => Some("mo"),
        'や' | 'ゃ' => Some("ya"),
        'ゆ' | 'ゅ' => Some("yu"),
        'よ' | 'ょ' => Some("yo"),
        'ら' => Some("ra"),
        'り' => Some("ri"),
        'る' => Some("ru"),
        'れ' => Some("re"),
        'ろ' => Some("ro"),
        'わ' | 'ゎ' => Some("wa"),
        'を' => Some("wo"),
        'ん' => Some("n"),
        'が' => Some("ga"),
        'ぎ' => Some("gi"),
        'ぐ' => Some("gu"),
        'げ' => Some("ge"),
        'ご' => Some("go"),
        'ざ' => Some("za"),
        'じ' => Some("ji"),
        'ず' => Some("zu"),
        'ぜ' => Some("ze"),
        'ぞ' => Some("zo"),
        'だ' => Some("da"),
        'ぢ' => Some("ji"),
        'づ' => Some("zu"),
        'デ' | 'で' => Some("de"),
        'ど' => Some("do"),
        'ば' => Some("ba"),
        'び' => Some("bi"),
        'ぶ' => Some("bu"),
        'べ' => Some("be"),
        'ぼ' => Some("bo"),
        'ぱ' => Some("pa"),
        'ぴ' => Some("pi"),
        'ぷ' => Some("pu"),
        'ぺ' => Some("pe"),
        'ぽ' => Some("po"),
        'ヴ' => Some("vu"),
        _ => None,
    }
}

fn cyrillic_romaji(ch: char) -> Option<&'static str> {
    match ch {
        'А' => Some("A"),
        'а' => Some("a"),
        'Б' => Some("B"),
        'б' => Some("b"),
        'В' => Some("V"),
        'в' => Some("v"),
        'Г' => Some("G"),
        'г' => Some("g"),
        'Д' => Some("D"),
        'д' => Some("d"),
        'Е' => Some("E"),
        'е' => Some("e"),
        'Ё' => Some("Yo"),
        'ё' => Some("yo"),
        'Ж' => Some("Zh"),
        'ж' => Some("zh"),
        'З' => Some("Z"),
        'з' => Some("z"),
        'И' => Some("I"),
        'и' => Some("i"),
        'Й' => Some("Y"),
        'й' => Some("y"),
        'К' => Some("K"),
        'к' => Some("k"),
        'Л' => Some("L"),
        'л' => Some("l"),
        'М' => Some("M"),
        'м' => Some("m"),
        'Н' => Some("N"),
        'н' => Some("n"),
        'О' => Some("O"),
        'о' => Some("o"),
        'П' => Some("P"),
        'п' => Some("p"),
        'Р' => Some("R"),
        'р' => Some("r"),
        'С' => Some("S"),
        'с' => Some("s"),
        'Т' => Some("T"),
        'т' => Some("t"),
        'У' => Some("U"),
        'у' => Some("u"),
        'Ф' => Some("F"),
        'ф' => Some("f"),
        'Х' => Some("Kh"),
        'х' => Some("kh"),
        'Ц' => Some("Ts"),
        'ц' => Some("ts"),
        'Ч' => Some("Ch"),
        'ч' => Some("ch"),
        'Ш' => Some("Sh"),
        'ш' => Some("sh"),
        'Щ' => Some("Shch"),
        'щ' => Some("shch"),
        'Ы' => Some("Y"),
        'ы' => Some("y"),
        'Э' => Some("E"),
        'э' => Some("e"),
        'Ю' => Some("Yu"),
        'ю' => Some("yu"),
        'Я' => Some("Ya"),
        'я' => Some("ya"),
        'Ъ' | 'ъ' | 'Ь' | 'ь' => Some(""),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn detects_non_latin_scripts_and_skips_latin() {
        assert!(!needs_romanization("Hello world 123!"));
        assert!(needs_romanization("一人ぼっちで昼休み"));
        assert!(needs_romanization("사랑해"));
        assert!(needs_romanization("Привет мир"));
    }

    #[test]
    fn offline_romanizer_handles_kana_hangul_and_cyrillic() {
        assert_eq!(romanize_offline("さようなら"), "sayounara");
        assert_eq!(romanize_offline("ノンユース"), "nonyuusu");
        assert_eq!(romanize_offline("ちょっと"), "chotto");
        assert_eq!(romanize_offline("안녕"), "annyeong");
        assert_eq!(romanize_offline("Привет"), "Privet");
    }

    #[test]
    fn parses_translate_dt_rm_response_aligned_by_line() {
        let sample = json!([
            [
                [null, null, null, "Hitoribocchi de hiruyasumi\nYurushite ne kimi no yume mo"]
            ],
            null,
            "ja"
        ]);
        let parsed = parse_translate_rm_response(&sample, 2).expect("2 lines");
        assert_eq!(
            parsed,
            vec![
                "Hitoribocchi de hiruyasumi",
                "Yurushite ne kimi no yume mo"
            ]
        );
        assert!(parse_translate_rm_response(&sample, 3).is_none());
    }
}
