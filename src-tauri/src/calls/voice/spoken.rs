//! An employee's words on either side of the speaking model: text it can say well, and its sound without the long
//! silences it leaves.

use super::VOICE_RATE;
use crate::office::plain_line;
use regex::Regex;
use std::sync::LazyLock;

/// What to say in place of what is written, in order.
static SAID_AS: LazyLock<Vec<(Regex, &str)>> = LazyLock::new(|| {
    [
        (r"<?(?:https?://|www\.)[^\s<>]*[^\s<>.,;:!?)\]]>?", "a link"),
        (r"(?i)\b(PR|pull request|issue|ticket) #(\d)", "$1 $2"),
        (r"(?i)\be\.g\.,?", "for example"),
        (r"(?i)\bi\.e\.,?", "that is"),
        (r"\s*(?:->|=>|→|⇒)\s*", " to "),
        (r"\s+&\s+", " and "),
        (r"~(\d)", "about $1"),
        (r"\s*—\s*|\s+–\s+|\s+\|\s+", ", "),
    ]
    .map(|(written, said)| (Regex::new(written).expect("a pattern that parses"), said))
    .into()
});

/// `text` as it should be said: no markdown or pictures, links as "a link", and signs as words. Money, dates and most
/// numbers are left to the speaking model, which reads them well. Pure.
pub(super) fn spoken(text: &str) -> String {
    let mut said = String::new();
    for line in text.lines() {
        let mut line = plain_line(&line.trim().trim_matches('|').replace("![", "["));
        for (written, as_said) in SAID_AS.iter() {
            line = written.replace_all(&line, *as_said).into_owned();
        }
        line.retain(|c| !is_picture(c));
        if !line.contains(char::is_alphanumeric) {
            continue;
        }
        if !said.is_empty() {
            said.push(' ');
        }
        said.push_str(&line.split_whitespace().collect::<Vec<_>>().join(" "));
        // A heading or a list item ends like a sentence, so the voice pauses after it.
        if !said.ends_with(['.', '?', '!', ',', ';', ':', '…', '"', '”', ')']) {
            said.push('.');
        }
    }
    said
}

/// Whether `c` is an emoji, an arrow or a tick, which have no sound. Pure.
fn is_picture(c: char) -> bool {
    matches!(c, '\u{2190}'..='\u{21FF}' | '\u{2600}'..='\u{27BF}' | '\u{2B00}'..='\u{2BFF}' | '\u{FE0F}' | '\u{200D}' | '\u{1F000}'..='\u{1FAFF}')
}

/// The most bytes said in one go. The speaking model starts later on a longer text, and drops words from one far longer.
const LONGEST_PART: usize = 160;

/// `text` in parts short enough to say, cut at the end of a sentence, else after a comma, else between words. Pure.
pub(super) fn parts(mut text: &str) -> Vec<&str> {
    let mut parts = vec![];
    while text.len() > LONGEST_PART {
        // The last cut leaves more than a word or two.
        let fits = &text[..text.floor_char_boundary(LONGEST_PART.min(text.len() * 3 / 4))];
        let after = |marks: &[char]| fits.rmatch_indices(' ').map(|(at, _)| at).find(|at| fits[..*at].ends_with(marks));
        let cut = after(&['.', '?', '!']).or_else(|| after(&[',', ';', ':'])).or_else(|| fits.rfind(' ')).unwrap_or(fits.len());
        parts.push(&text[..cut]);
        text = text[cut..].trim_start();
    }
    parts.push(text);
    parts
}

/// Sound under this level is silence: it is over the model's own hiss and under its softest consonants.
const SILENT: f32 = 0.02;

/// `ms` milliseconds of the voice, in samples.
const fn samples(ms: usize) -> usize {
    VOICE_RATE as usize * ms / 1000
}

/// Silence kept before the first sound.
const BEFORE: usize = samples(40);
/// The longest pause kept between two sounds.
const LONGEST_PAUSE: usize = samples(400);
/// Silence kept after the last sound.
const AFTER: usize = samples(120);
/// How long a cut takes to fade, so it never clicks.
const FADE: usize = samples(5);

/// Shortens the silences in a line as it is spoken: the model leaves over a tenth of a second before the first word,
/// more than half a second after the last, and both between the parts of a long text.
#[derive(Default)]
pub(super) struct Trim {
    started: bool,
    /// The silence since the last sound, kept until it is known to be a pause or the end.
    held: Vec<f32>,
}

impl Trim {
    /// Takes the next piece of sound and gives what can be played now, which may be nothing.
    pub(super) fn push(&mut self, piece: &[f32]) -> Vec<f32> {
        let sound = |v: &f32| v.abs() > SILENT;
        let (Some(first), Some(last)) = (piece.iter().position(sound), piece.iter().rposition(sound)) else {
            self.held.extend_from_slice(piece);
            return Vec::new();
        };
        let mut out = std::mem::take(&mut self.held);
        out.extend_from_slice(&piece[..first]);
        if !self.started {
            self.started = true;
            out.drain(..out.len().saturating_sub(BEFORE));
            fade_in(&mut out);
        } else if out.len() > LONGEST_PAUSE {
            let mut rest = out.split_off(out.len() - LONGEST_PAUSE / 2);
            out.truncate(LONGEST_PAUSE / 2);
            fade_out(&mut out);
            fade_in(&mut rest);
            out.append(&mut rest);
        }
        out.extend_from_slice(&piece[first..=last]);
        self.held.extend_from_slice(&piece[last + 1..]);
        out
    }

    /// The end of the line: the last of its sound, faded out.
    pub(super) fn end(mut self) -> Vec<f32> {
        self.held.truncate(if self.started { AFTER } else { 0 });
        fade_out(&mut self.held);
        self.held
    }
}

fn fade_in(pcm: &mut [f32]) {
    for (i, v) in pcm.iter_mut().take(FADE).enumerate() {
        *v *= i as f32 / FADE as f32;
    }
}

fn fade_out(pcm: &mut [f32]) {
    for (i, v) in pcm.iter_mut().rev().take(FADE).enumerate() {
        *v *= i as f32 / FADE as f32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_text_is_cut_where_a_voice_would_breathe_and_nothing_is_dropped() {
        assert_eq!(parts("Short."), ["Short."]);
        let sentence = "The build is green and the tests pass on every machine we have.";
        assert_eq!(parts(&[sentence; 3].join(" ")), [&[sentence; 2].join(" "), sentence]);
        let comma = format!("{}, {}", "and so on ".repeat(12).trim(), "until the end ".repeat(10).trim());
        assert!(parts(&comma)[0].ends_with("so on,"), "{:?}", parts(&comma));
        for text in ["word ".repeat(200).trim().into(), "é".repeat(500), comma] {
            let parts = parts(&text);
            assert!(parts.iter().all(|p| !p.is_empty() && p.len() <= LONGEST_PART), "{parts:?}");
            assert_eq!(parts.concat().replace(' ', ""), text.replace(' ', ""));
        }
    }

    #[test]
    fn markdown_links_and_signs_are_said_in_plain_words() {
        for (written, said) in [
            ("**Done.** The `build` passed", "Done. The build passed."),
            ("# Today\n- one\n- two", "Today. one. two."),
            ("See [the report](https://example.com/a_b) now.", "See the report now."),
            ("Look at https://example.com/a/b?x=1.", "Look at a link."),
            ("It is <https://example.com>, I think.", "It is a link, I think."),
            ("PR #12 is in, and issue #7 too.", "PR 12 is in, and issue 7 too."),
            ("It costs $49 at 3:15 pm.", "It costs $49 at 3:15 pm."),
            ("Some tests, e.g. the slow ones.", "Some tests, for example the slow ones."),
            ("The tests & the build — both green", "The tests and the build, both green."),
            ("5 → 9 in ~20 minutes", "5 to 9 in about 20 minutes."),
            ("| Name | Count |\n|---|---|\n| Mail | 4 |", "Name, Count. Mail, 4."),
            ("Shipped 🎉 ✅", "Shipped."),
            ("![a chart](https://example.com/c.png)", "a chart."),
            ("Shall I?", "Shall I?"),
            ("---\n```\n🎉", ""),
        ] {
            assert_eq!(spoken(written), said, "{written}");
        }
    }

    /// `ms` of a steady sound.
    fn sound(ms: usize) -> Vec<f32> {
        vec![0.5; samples(ms)]
    }

    /// `ms` of the model's hiss.
    fn hiss(ms: usize) -> Vec<f32> {
        vec![0.005; samples(ms)]
    }

    #[test]
    fn silences_are_shortened_and_sound_is_never_lost() {
        let line = [hiss(150), sound(300), hiss(100), sound(200), hiss(900), sound(100), hiss(700)].concat();
        for size in [samples(80), 7, line.len()] {
            let mut trim = Trim::default();
            let mut out: Vec<f32> = line.chunks(size).flat_map(|piece| trim.push(piece)).collect();
            out.extend(trim.end());
            assert_eq!(out.iter().filter(|v| **v == 0.5).count(), samples(600), "in pieces of {size}");
            let whole = if size == line.len() { 40 + 300 + 100 + 200 + 900 + 100 + 120 } else { 40 + 300 + 100 + 200 + 400 + 100 + 120 };
            assert_eq!(out.len(), samples(whole), "in pieces of {size}");
            assert_eq!((out[0], out[out.len() - 1]), (0.0, 0.0));
        }
    }

    #[test]
    fn a_line_with_no_sound_plays_nothing() {
        let mut trim = Trim::default();
        assert!(trim.push(&hiss(500)).is_empty());
        assert!(trim.end().is_empty());
    }
}
