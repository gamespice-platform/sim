// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use crate::game_frame::num;
use godot::classes::RefCounted;
use godot::prelude::*;
type Obj = Gd<Object>;
fn emoji(code: i64) -> bool {
    matches!(code,0x1f000..=0x1faff|0x2600..=0x27bf|0x2300..=0x23ff|0x2b05..=0x2b55|0xe0020..=0xe007f|0xfe0f|0x20e3|0xa9|0xae|0x203c|0x2049|0x2122|0x2139|0x2194..=0x21aa|0x24c2|0x25aa..=0x25fe|0x2934|0x2935|0x3030|0x303d|0x3297|0x3299)
}
fn controls(text: &str, newlines: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\r' if newlines => {}
            '\n' if newlines => out.push(ch),
            '\t' | '\n' | '\r' => out.push(' '),
            _ if matches!(ch as i64,0..=31|127..=159) => {}
            _ => out.push(ch),
        }
    }
    out
}
fn invisible(text: &str, keep: bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut was = false;
    while let Some(ch) = chars.next() {
        let code = ch as i64;
        let join = keep && code == 0x200d && was && chars.peek().is_some_and(|c| emoji(*c as i64));
        if join
            || !matches!(code,0x00ad|0x061c|0x180e|0x200b..=0x200f|0x202a..=0x202e|0x2060..=0x2064|0x2066..=0x206f|0xfeff)
        {
            out.push(ch)
        }
        was = emoji(code)
    }
    out
}
fn strip_emoji(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut was = false;
    for ch in text.chars() {
        let is = emoji(ch as i64);
        if !is && !(ch as i64 == 0x200d && was) {
            out.push(ch)
        }
        was = is;
    }
    out
}
fn collapse(text: &str, newlines: bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut spaces = 0;
    let mut lines = 0;
    for ch in text.chars() {
        if ch == '\n' && newlines {
            lines += 1;
            spaces = 0;
            if lines <= 2 {
                out.push(ch)
            }
        } else if ch == ' ' {
            spaces += 1;
            lines = 0;
            if spaces == 1 {
                out.push(ch)
            }
        } else {
            spaces = 0;
            lines = 0;
            out.push(ch)
        }
    }
    out
}
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '[' => out.push_str("[lb]"),
            ']' => out.push_str("[rb]"),
            _ => out.push(ch),
        }
    }
    out
}
// lowercased letters and digits, with the usual look-alikes read as the letter
fn folded(text: &str) -> impl Iterator<Item = char> {
    text.to_lowercase()
        .chars()
        .map(|ch| match ch {
            '0' => 'o',
            '1' | '!' => 'i',
            '3' => 'e',
            '4' | '@' => 'a',
            '5' | '$' => 's',
            '7' | '+' => 't',
            '8' => 'b',
            '|' => 'l',
            _ => ch,
        })
        .filter(char::is_ascii_alphanumeric)
        .collect::<Vec<_>>()
        .into_iter()
}
fn normalised(text: &str) -> String {
    let mut last = None;
    folded(text)
        .filter(|&ch| last.replace(ch) != Some(ch))
        .collect()
}
fn runs(text: &str) -> Vec<(char, usize)> {
    let mut out: Vec<(char, usize)> = Vec::new();
    for ch in folded(text) {
        match out.last_mut() {
            Some((last, count)) if *last == ch => *count += 1,
            _ => out.push((ch, 1)),
        }
    }
    out
}
// the word's letters in order, each repeated at least as often as the listed word has it:
// stretched spellings still match, while "ass" does not match "as"
fn holds(word: &[(char, usize)], listed: &[(char, usize)]) -> bool {
    !listed.is_empty()
        && word
            .windows(listed.len())
            .any(|at| at.iter().zip(listed).all(|(w, l)| w.0 == l.0 && w.1 >= l.1))
}
fn censor(text: &str, rules: &Obj) -> String {
    let words = rules.get("censor_words").to::<PackedStringArray>();
    if words.is_empty() {
        return text.to_owned();
    }
    let normalise = rules.get("censor_normalises").booleanize();
    let words = words
        .as_slice()
        .iter()
        .map(|w| w.to_string())
        .collect::<Vec<_>>();
    let replacement = rules.get("censor_replacement").stringify().to_string();
    let banned = banned(&words, normalise);
    text.split(' ')
        .map(|word| {
            if banned(word) {
                replacement.as_str()
            } else {
                word
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}
fn banned(words: &[String], normalise: bool) -> impl Fn(&str) -> bool + use<> {
    let (mut stretched, mut plain) = (Vec::new(), Vec::new());
    for word in words {
        if normalise {
            stretched.push(runs(word));
        } else if !word.is_empty() {
            plain.push(word.to_lowercase());
        }
    }
    move |word| {
        if normalise {
            let word = runs(word);
            stretched.iter().any(|listed| holds(&word, listed))
        } else {
            let word = word.to_lowercase();
            plain.iter().any(|listed| word.contains(listed.as_str()))
        }
    }
}
pub(super) fn name(text: &GString, limit: i64) -> GString {
    let out = collapse(
        &invisible(&controls(&text.to_string(), false), false),
        false,
    );
    let cut = out
        .trim_matches(|c: char| c <= ' ')
        .chars()
        .take(limit.max(0) as usize)
        .collect::<String>();
    let text = escape(cut.trim_matches(|c: char| c <= ' '));
    GString::from(&if text.is_empty() {
        "player".to_owned()
    } else {
        text
    })
}
pub(super) fn clean(text: &GString, rules: &Obj) -> Result<GString, String> {
    let lines = rules.get("allow_newlines").booleanize();
    let allow = rules.get("allow_emoji").booleanize();
    let mut out = controls(&text.to_string(), lines);
    if !allow && out.chars().any(|ch| emoji(ch as i64)) {
        if rules.get("refuse_emoji").booleanize() {
            return Err("Emoji are not allowed on this server.".to_owned());
        }
        out = strip_emoji(&out)
    }
    if rules.get("strip_invisible").booleanize() {
        out = invisible(&out, allow)
    }
    if rules.get("collapse_whitespace").booleanize() {
        out = collapse(&out, lines)
    }
    let text = out.trim_matches(|c: char| c <= ' ');
    if text.is_empty() {
        return Err("The message is empty.".to_owned());
    }
    let limit = num(rules, "max_length").max(0.) as usize;
    let len = text.chars().count();
    if len > limit && rules.get("refuse_over_length").booleanize() {
        return Err(format!(
            "The message is too long ({len} of {limit} characters)."
        ));
    }
    let mut text = text.chars().take(limit).collect::<String>();
    if rules.get("escape_markup").booleanize() {
        text = escape(&text)
    }
    text = censor(&text, rules);
    if text.trim_matches(|c: char| c <= ' ').is_empty() {
        return Err("The message is empty.".to_owned());
    }
    Ok(GString::from(&text))
}
#[derive(GodotClass)]
#[class(base=RefCounted,init,tool)]
pub struct GSSimChatFilter {
    base: Base<RefCounted>,
}
#[godot_api]
impl GSSimChatFilter {
    #[func]
    fn sanitise(text: GString, rules: Obj) -> Option<Obj> {
        match clean(&text, &rules) {
            Ok(text) => super::moderation::success(text.to_variant()),
            Err(reason) => super::moderation::fail("invalid", &reason, ""),
        }
    }
    #[func]
    fn strip_controls(text: GString, allow_newlines: bool) -> GString {
        GString::from(&controls(&text.to_string(), allow_newlines))
    }
    #[func]
    fn strip_invisible_chars(text: GString, #[opt(default = false)] keep_joiners: bool) -> GString {
        GString::from(&invisible(&text.to_string(), keep_joiners))
    }
    #[func]
    fn is_emoji(c: i64) -> bool {
        emoji(c)
    }
    #[func]
    fn has_emoji(text: GString) -> bool {
        text.to_string().chars().any(|ch| emoji(ch as i64))
    }
    #[func]
    fn strip_emoji(text: GString) -> GString {
        GString::from(&strip_emoji(&text.to_string()))
    }
    #[func]
    fn collapse(text: GString, allow_newlines: bool) -> GString {
        GString::from(&collapse(&text.to_string(), allow_newlines))
    }
    #[func]
    fn escape_bbcode(text: GString) -> GString {
        GString::from(&escape(&text.to_string()))
    }
    #[func]
    fn censor(text: GString, rules: Obj) -> GString {
        GString::from(&censor(&text.to_string(), &rules))
    }
    #[func]
    fn normalise(text: GString) -> GString {
        GString::from(&normalised(&text.to_string()))
    }
    #[func]
    fn clean_name(name_: GString, #[opt(default = 32)] max_length: i64) -> GString {
        name(&name_, max_length)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn censor_keeps_doubled_letters() {
        let banned = banned(&["ass".to_owned(), "freemoney".to_owned()], true);
        for word in [
            "ass",
            "a$$",
            "aaasssss",
            "a.s.s",
            "freeeemoneyyy",
            "fr33m0n3y",
        ] {
            assert!(banned(word), "{word}");
        }
        for word in ["as", "was", "has", "last", "fast", "money", "!!!", ""] {
            assert!(!banned(word), "{word}");
        }
    }
    #[test]
    fn normalise_collapses_leet_punctuation_and_doubles() {
        assert_eq!(normalised("Fr33-M0n3y"), "fremoney");
    }
}
