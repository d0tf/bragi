use crate::models::LyricsResult;
#[cfg(feature = "embed-jp-dict")]
use lindera::dictionary::load_dictionary;
use lindera::dictionary::load_fs_dictionary;
use lindera::mode::Mode;
use lindera::segmenter::Segmenter;
use pinyin::ToPinyin;
use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const REQUIRED_IPADIC_FILES: [&str; 9] = [
    "metadata.json",
    "char_def.bin",
    "matrix.mtx",
    "dict.trie",
    "dict.valsidx",
    "dict.vals",
    "dict.wordsidx",
    "dict.words",
    "unk.bin",
];

const MAX_ROMANIZE_LINES: usize = 2_000;
const MAX_ROMANIZE_TOTAL_BYTES: usize = 256 * 1024;

static EXTERNAL_DICT_DIR: OnceLock<PathBuf> = OnceLock::new();
static JP_SEGMENTER: OnceLock<Option<Segmenter>> = OnceLock::new();

/// Configure an external filesystem directory containing a prebuilt `lindera` IPADIC
/// dictionary (for example `%APPDATA%\com.bragi.desktop\dictionaries\ipadic-7.1.0`).
///
/// Must be called before `JP_SEGMENTER` is initialized; subsequent calls are ignored.
pub fn set_external_jp_dict_dir(dir: PathBuf) {
    let _ = EXTERNAL_DICT_DIR.set(dir);
}

/// Returns `true` when a Japanese morphological dictionary (external `mmap` or embedded IPADIC)
/// is available and loaded cleanly.
pub fn has_jp_morphological_dictionary() -> bool {
    jp_segmenter().is_some()
}

fn is_valid_external_dict_dir(dir: &Path) -> bool {
    dir.is_dir()
        && REQUIRED_IPADIC_FILES
            .iter()
            .all(|name| dir.join(name).is_file())
}

fn try_load_external_segmenter(dir: &Path) -> Result<Segmenter, String> {
    if !is_valid_external_dict_dir(dir) {
        return Err(format!(
            "External IPADIC dictionary directory is missing or incomplete: {}",
            dir.display()
        ));
    }
    let dict = load_fs_dictionary(dir).map_err(|e| {
        format!(
            "Failed to load external IPADIC dictionary at {}: {e}",
            dir.display()
        )
    })?;
    Ok(Segmenter::new(Mode::Normal, dict, None))
}

fn resolve_jp_segmenter() -> Option<Segmenter> {
    if let Some(dir) = EXTERNAL_DICT_DIR.get() {
        match try_load_external_segmenter(dir) {
            Ok(segmenter) => return Some(segmenter),
            Err(err) => {
                tracing::warn!("{err}");
            }
        }
    }

    #[cfg(feature = "embed-jp-dict")]
    match load_dictionary("embedded://ipadic") {
        Ok(dict) => return Some(Segmenter::new(Mode::Normal, dict, None)),
        Err(e) => {
            tracing::warn!("Failed to load embedded IPADIC dictionary: {e}");
        }
    }

    #[cfg(not(feature = "embed-jp-dict"))]
    tracing::info!(
        "No external Japanese IPADIC dictionary configured; using kana-only romanization fallback"
    );

    None
}

fn jp_segmenter() -> Option<&'static Segmenter> {
    JP_SEGMENTER.get_or_init(resolve_jp_segmenter).as_ref()
}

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

fn is_kana(ch: char) -> bool {
    let c = ch as u32;
    matches!(c, 0x3040..=0x309F | 0x30A0..=0x30FF | 0xFF66..=0xFF9F)
}

fn is_cjk_ideograph(ch: char) -> bool {
    let c = ch as u32;
    matches!(c, 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF)
}

fn is_hangul(ch: char) -> bool {
    ('\u{AC00}'..='\u{D7A3}').contains(&ch)
}

/// 100% offline, zero-network morphological post-processor for fetched lyrics (LRCLIB / YouTube Music).
/// - Japanese (Kanji + Kana): MeCab IPADIC (`lindera`) with accurate Kanji readings, particle rules, and natural word spacing.
/// - Chinese (Hanzi without Kana): spaced Pinyin (`pinyin`).
/// - Korean (Hangul): Revised Romanization with clean syllable boundaries.
/// - Cyrillic & Greek: Latin transliteration.
pub fn romanize_lyrics_result(result: &mut LyricsResult) {
    if result.instrumental {
        return;
    }

    if !result.lines.is_empty() {
        let song_is_japanese = result.lines.iter().any(|l| l.text.chars().any(is_kana));
        let mut processed_bytes: usize = 0;

        for line in result.lines.iter_mut().take(MAX_ROMANIZE_LINES) {
            if !needs_romanization(&line.text) {
                continue;
            }
            let next_bytes = processed_bytes.saturating_add(line.text.len());
            if next_bytes > MAX_ROMANIZE_TOTAL_BYTES {
                break;
            }
            processed_bytes = next_bytes;

            let rom = romanize_line(&line.text, song_is_japanese);
            let trimmed = rom.trim();
            if !trimmed.is_empty() && trimmed != line.text.trim() {
                line.romanized = Some(trimmed.to_string());
            }
        }
    } else if let Some(ref plain) = result.plain_text {
        if !needs_romanization(plain) {
            return;
        }
        let song_is_japanese = plain.chars().any(is_kana);
        let mut out_lines = Vec::new();
        let mut any_changed = false;
        let mut processed_bytes: usize = 0;

        for raw_line in plain.lines().take(MAX_ROMANIZE_LINES) {
            if needs_romanization(raw_line) {
                let next_bytes = processed_bytes.saturating_add(raw_line.len());
                if next_bytes > MAX_ROMANIZE_TOTAL_BYTES {
                    break;
                }
                processed_bytes = next_bytes;

                let rom = romanize_line(raw_line, song_is_japanese);
                let trimmed = rom.trim();
                if !trimmed.is_empty() && trimmed != raw_line.trim() {
                    any_changed = true;
                    out_lines.push(trimmed.to_string());
                } else {
                    out_lines.push(String::new());
                }
            } else {
                out_lines.push(String::new());
            }
        }

        if any_changed {
            result.romanized_plain_text = Some(out_lines.join("\n"));
        }
    }
}

/// Romanize a single lyric line offline into clean, spaced, readable Latin script.
pub fn romanize_line(input: &str, song_is_japanese: bool) -> String {
    let normalized = normalize_fullwidth_punctuation(input);
    let has_kana = normalized.chars().any(is_kana);
    let has_cjk = normalized.chars().any(is_cjk_ideograph);

    let raw = if has_kana || (song_is_japanese && has_cjk) {
        romanize_japanese(&normalized)
    } else if has_cjk {
        romanize_chinese(&normalized)
    } else {
        romanize_non_cjk(&normalized)
    };

    polish_romanized_line(&raw)
}

fn normalize_fullwidth_punctuation(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '　' => out.push(' '),
            '（' => out.push('('),
            '）' => out.push(')'),
            '「' | '『' => out.push('"'),
            '」' | '』' => out.push('"'),
            '、' => out.push_str(", "),
            '。' => out.push_str(". "),
            '！' => out.push('!'),
            '？' => out.push('?'),
            '…' => out.push_str("..."),
            '〜' | '～' => out.push('~'),
            '・' => out.push(' '),
            _ => out.push(ch),
        }
    }
    out
}

fn romanize_japanese(text: &str) -> String {
    let Some(segmenter) = jp_segmenter() else {
        return romanize_non_cjk(text);
    };

    let Ok(mut tokens) = segmenter.segment(Cow::Borrowed(text)) else {
        return romanize_non_cjk(text);
    };

    let mut out = String::with_capacity(text.len() * 2);
    let mut prev_was_jp = false;
    let mut prev_was_open_punct = false;

    for token in tokens.iter_mut() {
        let surface = token.surface.to_string();
        if surface.trim().is_empty() {
            if !out.ends_with(' ') && !out.is_empty() {
                out.push(' ');
            }
            prev_was_jp = false;
            prev_was_open_punct = false;
            continue;
        }

        let details = token.details();
        let pos = details.first().copied().unwrap_or("");
        let sub_pos = details.get(1).copied().unwrap_or("");
        let reading = details.get(7).copied().unwrap_or("*");
        let pron = details.get(8).copied().unwrap_or("*");

        let is_jp_token = surface.chars().any(|c| is_kana(c) || is_cjk_ideograph(c));
        let is_closing_punct = matches!(
            surface.as_str(),
            ")" | "]" | "\"" | "," | "." | "!" | "?" | "..." | "~" | ":" | ";"
        );
        let is_opening_punct = matches!(surface.as_str(), "(" | "[");

        // Determine whether this Japanese token attaches to the previous word without a space
        // (verb/adjective inflections, auxiliaries, suffixes, conjunctive particles like て/で/ながら)
        let attaches_to_prev = prev_was_jp
            && is_jp_token
            && (pos == "助動詞"
                || sub_pos == "接尾"
                || sub_pos == "非自立"
                || (pos == "助詞" && sub_pos == "接続助詞"));

        let piece = if !is_jp_token {
            if surface
                .chars()
                .any(|c| is_hangul(c) || cyrillic_romaji(c).is_some())
            {
                romanize_non_cjk(&surface)
            } else {
                surface.clone()
            }
        } else if pos == "助詞" && surface == "は" {
            "wa".to_string()
        } else if pos == "助詞" && surface == "へ" {
            "e".to_string()
        } else if pos == "助詞" && surface == "を" {
            "o".to_string()
        } else {
            let kana_src = if !reading.is_empty() && reading != "*" {
                reading
            } else if !pron.is_empty() && pron != "*" {
                pron
            } else {
                surface.as_str()
            };
            let converted = kana_to_hepburn(kana_src);
            if converted.chars().any(is_cjk_ideograph) {
                // Rare kanji absent from IPADIC: transliterate leftover ideographs cleanly
                romanize_leftover_cjk(&converted)
            } else {
                converted
            }
        };

        if piece.is_empty() {
            continue;
        }

        let needs_space = !out.is_empty()
            && !out.ends_with(' ')
            && !prev_was_open_punct
            && !is_closing_punct
            && !attaches_to_prev;

        // Avoid breaking contractions or ASCII punctuation like `don't` / `born...`
        let is_ascii_continuation = !is_jp_token
            && !prev_was_jp
            && (piece.starts_with('\'') || piece.starts_with('.') || out.ends_with('\''));

        if needs_space && !is_ascii_continuation {
            out.push(' ');
        }

        out.push_str(&piece);
        prev_was_jp = is_jp_token;
        prev_was_open_punct = is_opening_punct;
    }

    out
}

fn romanize_chinese(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 2);
    let mut prev_was_han = false;

    for ch in text.chars() {
        if let Some(py) = ch.to_pinyin() {
            if !out.is_empty() && !out.ends_with(' ') && !out.ends_with('(') {
                out.push(' ');
            }
            out.push_str(py.plain());
            prev_was_han = true;
        } else {
            if prev_was_han && ch.is_alphanumeric() && !out.ends_with(' ') {
                out.push(' ');
            }
            if is_hangul(ch) {
                out.push_str(&romanize_hangul_syllable(ch));
            } else if let Some(cyr) = cyrillic_romaji(ch) {
                out.push_str(cyr);
            } else {
                out.push(ch);
            }
            prev_was_han = false;
        }
    }

    out
}

fn romanize_leftover_cjk(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 2);
    for ch in text.chars() {
        if is_cjk_ideograph(ch) {
            if let Some(py) = ch.to_pinyin() {
                out.push_str(py.plain());
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn romanize_non_cjk(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len() * 2);
    let mut i = 0;

    while i < chars.len() {
        let ch = chars[i];
        if is_hangul(ch) {
            out.push_str(&romanize_hangul_syllable(ch));
            i += 1;
            continue;
        }
        if is_kana(ch) {
            let start = i;
            while i < chars.len() && (is_kana(chars[i]) || chars[i] == 'ー') {
                i += 1;
            }
            let slice: String = chars[start..i].iter().collect();
            out.push_str(&kana_to_hepburn(&slice));
            continue;
        }
        if let Some(cyr) = cyrillic_romaji(ch) {
            out.push_str(cyr);
            i += 1;
            continue;
        }
        if let Some(gr) = greek_romaji(ch) {
            out.push_str(gr);
            i += 1;
            continue;
        }
        out.push(ch);
        i += 1;
    }

    out
}

fn polish_romanized_line(raw: &str) -> String {
    let collapsed = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let cleaned = collapsed
        .replace(" ,", ",")
        .replace(" .", ".")
        .replace(" !", "!")
        .replace(" ?", "?")
        .replace("( ", "(")
        .replace(" )", ")");

    // Capitalize the first ASCII letter of the line for clean readability
    let mut out = String::with_capacity(cleaned.len());
    let mut capitalized = false;
    for ch in cleaned.chars() {
        if !capitalized && ch.is_ascii_alphabetic() {
            out.push(ch.to_ascii_uppercase());
            capitalized = true;
        } else {
            out.push(ch);
        }
    }
    out.trim().to_string()
}

fn kana_to_hepburn(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len() * 2);
    let mut i = 0;

    while i < chars.len() {
        let ch = chars[i];

        // Small tsu gemination (っ / ッ)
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

        // Prolonged sound mark (ー)
        if ch == 'ー' {
            if let Some(last_v) = out.chars().last() {
                if matches!(last_v, 'a' | 'i' | 'u' | 'e' | 'o') {
                    out.push(last_v);
                }
            }
            i += 1;
            continue;
        }

        // Digraphs (きゃ, しゅ, ちょ, イェ, etc.)
        if let Some(&next) = chars.get(i + 1) {
            if let Some(di) = kana_digraph_romaji(ch, next) {
                out.push_str(di);
                i += 2;
                continue;
            }
        }

        // Single Kana
        if let Some(rom) = kana_single_romaji(ch) {
            out.push_str(rom);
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

    format!(
        "{}{}{}",
        INITIALS[initial], MEDIALS[medial], FINALS[final_c]
    )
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
        ('し', 'ぇ') => Some("she"),
        ('ち', 'ゃ') => Some("cha"),
        ('ち', 'ゅ') => Some("chu"),
        ('ち', 'ょ') => Some("cho"),
        ('ち', 'ぇ') => Some("che"),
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
        ('じ', 'ぇ') => Some("je"),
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
        ('い', 'ぇ') => Some("ye"),
        ('ゔ', 'ぁ') => Some("va"),
        ('ゔ', 'ぃ') => Some("vi"),
        ('ゔ', 'ぇ') => Some("ve"),
        ('ゔ', 'ぉ') => Some("vo"),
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
        'を' => Some("o"),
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
        'で' => Some("de"),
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
        'ゔ' => Some("vu"),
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

fn greek_romaji(ch: char) -> Option<&'static str> {
    match ch {
        'Α' | 'Ά' => Some("A"),
        'α' | 'ά' => Some("a"),
        'Β' => Some("V"),
        'β' => Some("v"),
        'Γ' => Some("G"),
        'γ' => Some("g"),
        'Δ' => Some("D"),
        'δ' => Some("d"),
        'Ε' | 'Έ' => Some("E"),
        'ε' | 'έ' => Some("e"),
        'Ζ' => Some("Z"),
        'ζ' => Some("z"),
        'Η' | 'Ή' => Some("I"),
        'η' | 'ή' => Some("i"),
        'Θ' => Some("Th"),
        'θ' => Some("th"),
        'Ι' | 'Ί' => Some("I"),
        'ι' | 'ί' => Some("i"),
        'Κ' => Some("K"),
        'κ' => Some("k"),
        'Λ' => Some("L"),
        'λ' => Some("l"),
        'Μ' => Some("M"),
        'μ' => Some("m"),
        'Ν' => Some("N"),
        'ν' => Some("n"),
        'Ξ' => Some("X"),
        'ξ' => Some("x"),
        'Ο' | 'Ό' => Some("O"),
        'ο' | 'ό' => Some("o"),
        'Π' => Some("P"),
        'π' => Some("p"),
        'Ρ' => Some("R"),
        'ρ' => Some("r"),
        'Σ' => Some("S"),
        'σ' | 'ς' => Some("s"),
        'Τ' => Some("T"),
        'τ' => Some("t"),
        'Υ' | 'Ύ' => Some("Y"),
        'υ' | 'ύ' => Some("y"),
        'Φ' => Some("F"),
        'φ' => Some("f"),
        'Χ' => Some("Ch"),
        'χ' => Some("ch"),
        'Ψ' => Some("Ps"),
        'ψ' => Some("ps"),
        'Ω' | 'Ώ' => Some("O"),
        'ω' | 'ώ' => Some("o"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::LyricsProviderId;
    use crate::models::LyricLine;

    #[test]
    fn detects_non_latin_scripts_and_skips_latin() {
        assert!(!needs_romanization("Hello world 123!"));
        assert!(needs_romanization("一人ぼっちで昼休み"));
        assert!(needs_romanization("사랑해"));
        assert!(needs_romanization("Привет мир"));
    }

    #[cfg(feature = "embed-jp-dict")]
    #[test]
    fn japanese_morphological_romaji_reads_kanji_particles_and_spaces_cleanly() {
        assert!(has_jp_morphological_dictionary());
        let l1 = romanize_line("しょうもない音で掠れた生命", true);
        assert!(!needs_romanization(&l1), "leftover non-latin in: {l1}");
        assert!(l1.to_lowercase().contains("oto"), "expected 'oto' in: {l1}");
        assert!(
            l1.to_lowercase().contains("seimei"),
            "expected 'seimei' in: {l1}"
        );
        assert!(l1.contains(' '), "expected word spacing in: {l1}");

        let l2 = romanize_line("今後千年草も生えない砂の惑星さ", true);
        assert!(!needs_romanization(&l2), "leftover non-latin in: {l2}");
        assert!(l2.to_lowercase().contains("suna no wakusei"), "got: {l2}");

        let l3 = romanize_line("一人ぼっちで昼休み", true);
        assert!(!needs_romanization(&l3), "leftover non-latin in: {l3}");
        assert!(l3.to_lowercase().contains("hiruyasumi"), "got: {l3}");

        // Particle `は` must read as `wa`, not `ha`
        let l4 = romanize_line("ぼくはここにいる", true);
        assert!(
            l4.to_lowercase().contains(" wa "),
            "expected particle 'wa' in: {l4}"
        );

        // Mixed English + Katakana line preserves English cleanly
        let l5 = romanize_line(
            "back to the history and remember when i was born... （イェイ）",
            true,
        );
        assert!(!needs_romanization(&l5), "leftover non-latin in: {l5}");
        assert!(l5.contains("(yei)") || l5.contains("(iei)"), "got: {l5}");
    }

    #[test]
    fn handles_chinese_pinyin_korean_hangul_and_cyrillic() {
        let zh = romanize_line("我爱你", false);
        assert_eq!(zh, "Wo ai ni");

        let ko = romanize_line("사랑해 안녕", false);
        assert_eq!(ko, "Saranghae annyeong");

        let ru = romanize_line("Привет мир", false);
        assert_eq!(ru, "Privet mir");
    }

    #[test]
    fn kana_romanization_works_without_morphological_dictionary() {
        // Pure kana lines must romanize cleanly via the built-in Hepburn converter
        // in both embedded and `--no-default-features` slim builds.
        let fallback_kana = polish_romanized_line(&romanize_non_cjk(
            &normalize_fullwidth_punctuation("ひらがな と カタカナ"),
        ));
        assert_eq!(fallback_kana, "Hiragana to katakana");

        let common_kana = romanize_line("ありがとう カタカナ", true);
        assert_eq!(common_kana, "Arigatou katakana");

        let prolonged_and_sokuon = romanize_line("インターネット・カフェ きっと", true);
        assert_eq!(prolonged_and_sokuon, "Intaanetto kafe kitto");

        // Graceful fallback on mixed Kanji + Kana directly via `romanize_non_cjk`
        // (and `romanize_line` when compiled without `embed-jp-dict`): never panics.
        let mixed_fallback = polish_romanized_line(&romanize_non_cjk("東京のさくら"));
        assert!(
            mixed_fallback.to_lowercase().contains("sakura"),
            "expected kana conversion in mixed fallback: {mixed_fallback}"
        );

        #[cfg(not(feature = "embed-jp-dict"))]
        {
            assert!(!has_jp_morphological_dictionary());
            assert_eq!(
                romanize_line("ひらがな と カタカナ", true),
                "Hiragana to katakana"
            );
            let slim_mixed = romanize_line("東京のさくら", true);
            assert!(
                slim_mixed.to_lowercase().contains("sakura"),
                "expected graceful kana fallback in slim build: {slim_mixed}"
            );
        }
    }

    #[test]
    fn external_dict_validation_rejects_missing_or_incomplete_dir_gracefully() {
        let missing = std::env::temp_dir().join(format!(
            "bragi-romanize-missing-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        assert!(!is_valid_external_dict_dir(&missing));
        assert!(try_load_external_segmenter(&missing).is_err());

        let partial = std::env::temp_dir().join(format!(
            "bragi-romanize-partial-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::create_dir_all(&partial).expect("create temp partial dict dir");
        std::fs::write(partial.join("metadata.json"), b"{}").expect("write partial metadata");
        assert!(!is_valid_external_dict_dir(&partial));
        assert!(try_load_external_segmenter(&partial).is_err());

        // Even if all 9 filenames exist with corrupt bytes, loading fails cleanly without panicking.
        for name in REQUIRED_IPADIC_FILES {
            std::fs::write(partial.join(name), b"corrupt").expect("write dummy dict file");
        }
        assert!(is_valid_external_dict_dir(&partial));
        assert!(try_load_external_segmenter(&partial).is_err());

        let _ = std::fs::remove_dir_all(&partial);
    }

    #[test]
    fn romanize_lyrics_result_enforces_line_and_byte_caps() {
        let mut synced_line_cap = LyricsResult {
            provider: LyricsProviderId::Lrclib,
            title: "Cap".into(),
            artist: "Test".into(),
            synced: true,
            inexact: false,
            instrumental: false,
            lines: (0..(MAX_ROMANIZE_LINES + 50))
                .map(|i| LyricLine {
                    time_ms: i as u64 * 1_000,
                    duration_ms: 1_000,
                    text: "さくら".into(),
                    words: Vec::new(),
                    romanized: None,
                })
                .collect(),
            plain_text: None,
            romanized_plain_text: None,
        };
        romanize_lyrics_result(&mut synced_line_cap);
        assert!(
            synced_line_cap.lines[..MAX_ROMANIZE_LINES]
                .iter()
                .all(|l| l.romanized.is_some())
        );
        assert!(
            synced_line_cap.lines[MAX_ROMANIZE_LINES..]
                .iter()
                .all(|l| l.romanized.is_none())
        );

        let chunk = "あ".repeat(350); // 1,050 UTF-8 bytes
        let expected_synced_count = MAX_ROMANIZE_TOTAL_BYTES / chunk.len();
        let mut synced_byte_cap = LyricsResult {
            provider: LyricsProviderId::Lrclib,
            title: "ByteCap".into(),
            artist: "Test".into(),
            synced: true,
            inexact: false,
            instrumental: false,
            lines: (0..400)
                .map(|i| LyricLine {
                    time_ms: i as u64 * 1_000,
                    duration_ms: 1_000,
                    text: chunk.clone(),
                    words: Vec::new(),
                    romanized: None,
                })
                .collect(),
            plain_text: None,
            romanized_plain_text: None,
        };
        romanize_lyrics_result(&mut synced_byte_cap);
        assert_eq!(
            synced_byte_cap
                .lines
                .iter()
                .filter(|l| l.romanized.is_some())
                .count(),
            expected_synced_count
        );
        assert!(
            synced_byte_cap.lines[expected_synced_count..]
                .iter()
                .all(|l| l.romanized.is_none())
        );

        let mut plain_line_cap = LyricsResult {
            provider: LyricsProviderId::Lrclib,
            title: "PlainCap".into(),
            artist: "Test".into(),
            synced: false,
            inexact: false,
            instrumental: false,
            lines: Vec::new(),
            plain_text: Some(vec!["さくら"; MAX_ROMANIZE_LINES + 50].join("\n")),
            romanized_plain_text: None,
        };
        romanize_lyrics_result(&mut plain_line_cap);
        let plain_out = plain_line_cap
            .romanized_plain_text
            .as_deref()
            .expect("plain line cap output should exist");
        assert_eq!(plain_out.lines().count(), MAX_ROMANIZE_LINES);

        let mut plain_lines = vec!["English".to_string(), "さくら".to_string()];
        plain_lines.extend(std::iter::repeat_n(chunk, 400));
        let mut plain_byte_cap = LyricsResult {
            provider: LyricsProviderId::Lrclib,
            title: "PlainByteCap".into(),
            artist: "Test".into(),
            synced: false,
            inexact: false,
            instrumental: false,
            lines: Vec::new(),
            plain_text: Some(plain_lines.join("\n")),
            romanized_plain_text: None,
        };
        romanize_lyrics_result(&mut plain_byte_cap);
        let aligned: Vec<&str> = plain_byte_cap
            .romanized_plain_text
            .as_deref()
            .expect("plain byte cap output should exist")
            .split('\n')
            .collect();
        assert_eq!(aligned[0], "");
        assert_eq!(aligned[1], "Sakura");
        assert!(aligned.len() < 402);
    }
}
