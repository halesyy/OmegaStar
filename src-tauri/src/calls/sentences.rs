//! Cuts what an employee writes into the sentences a call speaks, each as soon as it is whole. Their words arrive twice:
//! in pieces as they are written, then again as the whole message.

/// Shortened words whose full stop ends no sentence.
const SHORTENED: [&str; 15] = ["e.g", "i.e", "etc", "vs", "mr", "mrs", "ms", "dr", "prof", "st", "approx", "inc", "ltd", "a.m", "p.m"];

/// The message being written, and how much of it has been given out as sentences.
#[derive(Default)]
pub struct Sentences {
    text: String,
    /// The bytes of `text` given out, always at a character's start.
    taken: usize,
}

impl Sentences {
    /// Takes the next piece of the message, and gives the sentences it completes.
    pub fn piece(&mut self, piece: &str) -> Vec<String> {
        self.text.push_str(piece);
        let mut out = vec![];
        while let Some(end) = end_of_sentence(&self.text[self.taken..]) {
            self.take(end, &mut out);
        }
        out
    }

    /// Takes the message whole, once it is written, and gives the sentences its pieces did not carry.
    pub fn whole(&mut self, message: &str) -> Vec<String> {
        // The pieces are the start of the message. Should they ever differ, the pieces stand, as they were spoken.
        if let Some(rest) = message.strip_prefix(self.text.as_str()) {
            self.text.push_str(rest);
        }
        let mut out = self.piece("");
        self.take(self.text.len() - self.taken, &mut out);
        *self = Sentences::default();
        out
    }

    /// Whether a message has begun and is not yet whole.
    pub fn writing(&self) -> bool {
        !self.text.is_empty()
    }

    /// Gives out the next `len` bytes, when there is a word in them to say.
    fn take(&mut self, len: usize, out: &mut Vec<String>) {
        let sentence = self.text[self.taken..self.taken + len].trim();
        if sentence.chars().any(char::is_alphanumeric) {
            out.push(sentence.to_string());
        }
        self.taken += len;
    }
}

/// Where the first whole sentence of `text` ends, in bytes, or `None` while it may go on. A sentence ends at a line's
/// end, or at `.`, `!`, `?` or `…` with a space after it, so "3.5" and "v0.7.1" stay whole.
fn end_of_sentence(text: &str) -> Option<usize> {
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        if c == '\n' {
            return Some(at + 1);
        }
        if !matches!(c, '.' | '!' | '?' | '…') {
            continue;
        }
        // A closing quote, bracket or a second mark belongs to the sentence.
        while chars.next_if(|(_, c)| matches!(c, '.' | '!' | '?' | '…' | '"' | '\'' | '”' | '’' | ')' | ']' | '*' | '_')).is_some() {}
        let &(end, next) = chars.peek()?;
        if next.is_whitespace() && !(c == '.' && goes_on(&text[..at])) {
            return Some(end);
        }
    }
    None
}

/// Whether the full stop after `before` ends a shortened word, an initial or a list's number rather than a sentence.
fn goes_on(before: &str) -> bool {
    let word = before.rsplit(char::is_whitespace).next().unwrap_or(before);
    let first = word.len() == before.trim_start().len();
    let word = word.trim_start_matches(|c: char| !c.is_alphanumeric());
    let initial = word.chars().count() == 1 && word.chars().all(char::is_uppercase) && word != "I";
    let number = first && !word.is_empty() && word.chars().all(|c| c.is_ascii_digit());
    initial || number || SHORTENED.contains(&word.to_lowercase().as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sentences of `text` when it is written a character at a time.
    fn by_character(text: &str) -> Vec<String> {
        let mut s = Sentences::default();
        let mut out: Vec<String> = text.chars().flat_map(|c| s.piece(&c.to_string())).collect();
        out.extend(s.whole(text));
        out
    }

    #[test]
    fn each_sentence_comes_out_once_and_as_soon_as_it_is_whole() {
        let mut s = Sentences::default();
        assert_eq!(s.piece("The café order"), Vec::<String>::new());
        assert_eq!(s.piece(" is late. Sh"), ["The café order is late."]);
        assert!(s.writing());
        assert_eq!(s.piece("all I ring them?"), Vec::<String>::new(), "it may go on");
        assert_eq!(s.whole("The café order is late. Shall I ring them?"), ["Shall I ring them?"]);
        assert!(!s.writing());
        assert_eq!(s.piece("Right. "), ["Right."], "the next message starts afresh");
    }

    #[test]
    fn a_message_that_came_in_no_pieces_or_only_some_is_still_said_whole() {
        assert_eq!(Sentences::default().whole("One. Two!"), ["One.", "Two!"]);
        let mut s = Sentences::default();
        assert_eq!(s.piece("One. Tw"), ["One."]);
        assert_eq!(s.whole("One. Two! Three"), ["Two!", "Three"]);
        assert_eq!(s.piece("Een. Twee"), ["Een."]);
        assert_eq!(s.whole("One. Two."), ["Twee"], "what differs is never said twice");
    }

    #[test]
    fn a_full_stop_inside_a_number_a_version_or_a_shortened_word_ends_nothing() {
        for (text, sentences) in [
            ("It costs $3.50 a jar. Version v0.7.1 is out.", vec!["It costs $3.50 a jar.", "Version v0.7.1 is out."]),
            ("Take a day off, e.g. Friday. Or i.e. never.", vec!["Take a day off, e.g. Friday.", "Or i.e. never."]),
            ("Dr. Osei rang at 9 a.m. today. J. Smith did too.", vec!["Dr. Osei rang at 9 a.m. today.", "J. Smith did too."]),
            ("1. Ring Zoë.\n2. Pay her.", vec!["1. Ring Zoë.", "2. Pay her."]),
            ("She said \"no way!\" Then she left… I think.", vec!["She said \"no way!\"", "Then she left…", "I think."]),
            ("Really?! Yes, I. Am.", vec!["Really?!", "Yes, I.", "Am."]),
            ("First line\nSecond line\n\n---\n", vec!["First line", "Second line"]),
            ("ありがとう。はい", vec!["ありがとう。はい"]),
        ] {
            assert_eq!(by_character(text), sentences, "{text}");
            assert_eq!(Sentences::default().whole(text), sentences, "{text}");
        }
    }
}
