//! When a turn starts and ends: from "is there a voice in this window" and the words found so far to what an ear
//! noticed. It holds no model, so its rules can be tested alone.

use super::{Heard, EAR_RATE};

/// The samples in one window, the step at which a voice is looked for: 32 ms.
pub(super) const WINDOW: usize = 512;

/// `ms` milliseconds in windows.
const fn windows(ms: usize) -> usize {
    ms * EAR_RATE as usize / 1000 / WINDOW
}

/// A voice this long is someone speaking, not a click or a cough.
const STARTS: usize = windows(200);
/// Sound kept from before a voice was noticed, so the first word is whole.
const BEFORE: usize = 300 * EAR_RATE as usize / 1000;
/// Quiet this long may be the end, so the words are worth finding.
const PAUSE: usize = windows(200);
/// Quiet this long after a sound that was no words lets the employee carry on.
const SETTLES: usize = windows(256);
/// Quiet this long after words ends the turn, however finished they sound: people stop to breathe and think between
/// sentences, and an early end sends one request as several.
const WAITS: usize = windows(2000);
/// A voice this long after a pause means they carried on.
const CARRIES_ON: usize = windows(100);
/// A stretch this long is not listened to again when they carry on: its words are kept at the pause.
const LONG: usize = 5 * EAR_RATE as usize;
/// The longest stretch without a pause before its words are found anyway.
const LONGEST: usize = 8 * EAR_RATE as usize;

/// Sound to find the words in.
pub(super) struct Job {
    pub id: u64,
    pub clip: Vec<f32>,
    /// Whether it was asked for at a pause, so it is not needed once they carry on. A stretch cut while they speak is.
    pub at_pause: bool,
}

/// What a job found.
pub(super) struct Answer {
    pub id: u64,
    pub words: String,
}

/// One side of a conversation, followed window by window.
#[derive(Default)]
pub(super) struct Turn {
    /// The sound whose words are not kept yet, or the last moment of it while no one speaks.
    clip: Vec<f32>,
    speaking: bool,
    /// Windows with a voice in a row, up to now.
    voiced: usize,
    /// Windows since they last spoke.
    quiet: usize,
    /// The words of the stretches already cut off, in order, each `None` until its job answers.
    parts: Vec<(u64, Option<String>)>,
    /// The job for this pause, and how much of `clip` it covers.
    asked: Option<(u64, usize)>,
    answer: Option<Answer>,
    /// The words so far were given at this pause.
    told: bool,
    /// The last job's number.
    jobs: u64,
}

impl Turn {
    /// Takes the next window, and gives what was noticed and any words to find.
    pub(super) fn window(&mut self, pcm: &[f32], voice: bool) -> (Option<Heard>, Option<Job>) {
        self.clip.extend_from_slice(pcm);
        self.voiced = if voice { self.voiced + 1 } else { 0 };
        if !self.speaking {
            if self.voiced == STARTS {
                self.speaking = true;
                return (Some(Heard::Speaking), None);
            }
            if !voice {
                self.clip.drain(..self.clip.len().saturating_sub(BEFORE));
            }
            return (None, None);
        }
        self.quiet += 1;
        if self.voiced >= CARRIES_ON {
            self.carry_on();
        }
        let job = if self.quiet == PAUSE && self.asked.is_none() {
            let clip = self.clip.clone();
            let id = self.next_job();
            self.asked = Some((id, clip.len()));
            Some(Job { id, clip, at_pause: true })
        } else if self.asked.is_none() && self.clip.len() >= LONGEST {
            let clip = self.clip.drain(..quietest(&self.clip)).collect();
            let id = self.next_job();
            self.parts.push((id, None));
            Some(Job { id, clip, at_pause: false })
        } else {
            None
        };
        (self.settle(), job)
    }

    /// Takes what a job found, and gives what that settles.
    pub(super) fn answered(&mut self, answer: Answer) -> Option<Heard> {
        if let Some((_, words)) = self.parts.iter_mut().find(|(id, _)| *id == answer.id) {
            *words = Some(answer.words);
        } else if self.is_asking(answer.id) {
            self.answer = Some(answer);
        }
        self.settle()
    }

    /// Whether the job `id` is still the one for this pause.
    pub(super) fn is_asking(&self, id: u64) -> bool {
        self.asked.is_some_and(|(asked, _)| asked == id)
    }

    fn next_job(&mut self) -> u64 {
        self.jobs += 1;
        self.jobs
    }

    /// They spoke again: what this pause found is dropped, or kept when it was a long stretch.
    fn carry_on(&mut self) {
        self.quiet = 0;
        self.told = false;
        if let (Some((id, length)), Some(answer)) = (self.asked.take(), self.answer.take()) {
            if length >= LONG {
                self.parts.push((id, Some(answer.words)));
                self.clip.drain(..length);
            }
        }
    }

    /// Gives the words once they are found, and ends the turn once the quiet has gone on.
    fn settle(&mut self) -> Option<Heard> {
        let answer = self.answer.as_ref().filter(|_| self.voiced == 0 && self.quiet >= SETTLES)?;
        let mut words = Vec::with_capacity(self.parts.len() + 1);
        for (_, part) in &self.parts {
            words.push(part.as_deref()?.trim());
        }
        words.push(answer.words.trim());
        words.retain(|w| !w.is_empty());
        let said = words.join(" ");
        let heard = if !is_words(&said) {
            Heard::Nothing
        } else if self.quiet >= WAITS {
            Heard::Said(said)
        } else {
            return (!std::mem::replace(&mut self.told, true)).then_some(Heard::Paused(said));
        };
        let keep = self.clip.len() - self.clip.len().min(BEFORE.min(self.quiet * WINDOW));
        *self = Self { clip: self.clip.split_off(keep), jobs: self.jobs, ..Self::default() };
        Some(heard)
    }
}

/// Where to cut a long stretch: the middle of its quietest tenth of a second. That is a breath and not the inside of a
/// word when the search is wide, so only the first three seconds are left out. Pure.
fn quietest(clip: &[f32]) -> usize {
    const TENTH: usize = EAR_RATE as usize / 10;
    let from = 3 * EAR_RATE as usize;
    let energy = |at: &usize| clip[*at..at + TENTH].iter().map(|v| v * v).sum::<f32>();
    let quietest = (from..clip.len().saturating_sub(TENTH)).step_by(TENTH / 10).min_by(|a, b| energy(a).total_cmp(&energy(b)));
    quietest.map_or(clip.len(), |at| at + TENTH / 2)
}

/// Whether `said` holds any word beyond sounds of agreement and thinking, such as "mm-hm", "uh-huh" and "um". Pure.
fn is_words(said: &str) -> bool {
    let mut before = String::new();
    said.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).any(|word| {
        let mut short: Vec<char> = word.chars().collect();
        short.dedup();
        let sound = matches!(short.iter().collect::<String>().as_str(), "m" | "hm" | "mhm" | "um" | "uh") || (word == "huh" && before == "uh");
        before = word.into();
        !sound
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A turn fed sound by the millisecond, whose jobs are answered at once with the next of `answers`.
    struct Told {
        turn: Turn,
        answers: Vec<&'static str>,
        jobs: Vec<usize>,
        heard: Vec<Heard>,
        now: usize,
    }

    impl Told {
        fn new(answers: &[&'static str]) -> Self {
            Self { turn: Turn::default(), answers: answers.iter().rev().copied().collect(), jobs: vec![], heard: vec![], now: 0 }
        }

        /// Feeds `ms` of a voice or of quiet.
        fn hear(mut self, ms: usize, voice: bool) -> Self {
            let pcm = [if voice { 0.3 } else { 0.0 }; WINDOW];
            for _ in 0..ms.div_ceil(32) {
                self.now += 32;
                let (heard, job) = self.turn.window(&pcm, voice);
                self.heard.extend(heard);
                if let Some(job) = job {
                    self.jobs.push(job.clip.len());
                    let words = self.answers.pop().expect("an answer for each job").into();
                    self.heard.extend(self.turn.answered(Answer { id: job.id, words }));
                }
            }
            self
        }

        fn voice(self, ms: usize) -> Self {
            self.hear(ms, true)
        }

        fn quiet(self, ms: usize) -> Self {
            self.hear(ms, false)
        }
    }

    fn said(words: &str) -> Heard {
        Heard::Said(words.into())
    }

    fn paused(words: &str) -> Heard {
        Heard::Paused(words.into())
    }

    #[test]
    fn a_line_is_said_after_two_seconds_of_quiet_however_finished_it_sounds() {
        for line in ["Ship it.", "Which shop was that?", "Go ahead and"] {
            let told = Told::new(&[line]).quiet(1000).voice(900).quiet(1950);
            assert_eq!(told.heard, [Heard::Speaking, paused(line)], "{line}");
            let told = told.quiet(64);
            assert_eq!(told.heard, [Heard::Speaking, paused(line), said(line)]);
            let sound = told.jobs[0] / 16;
            assert!((1300..1500).contains(&sound), "the line, 300 ms before it and the pause after: {sound} ms");
        }
    }

    #[test]
    fn a_click_or_a_cough_starts_nothing() {
        let told = Told::new(&[]).quiet(500).voice(150).quiet(500).voice(60).quiet(5000);
        assert_eq!(told.heard, []);
        assert!(told.turn.clip.len() <= BEFORE, "silence is not kept");
    }

    #[test]
    fn sentences_with_long_pauses_between_are_one_turn() {
        let so_far = ["Check the site.", "Check the site. Is it up?", "Check the site. Is it up? Then tell Sam."];
        let told = Told::new(&so_far).voice(900).quiet(1000).voice(900).quiet(1800).voice(900).quiet(2100);
        assert_eq!(told.heard, [Heard::Speaking, paused(so_far[0]), paused(so_far[1]), paused(so_far[2]), said(so_far[2])]);
    }

    #[test]
    fn a_click_in_the_quiet_does_not_hold_the_turn_open() {
        let told = Told::new(&["Go ahead and"]).voice(1000).quiet(1000).voice(32).quiet(1000);
        assert_eq!(told.heard, [Heard::Speaking, paused("Go ahead and"), said("Go ahead and")]);
    }

    #[test]
    fn sounds_of_agreement_and_noise_are_nothing_and_short_answers_are_words() {
        for sound in ["", "Mm-hm.", "Mhm", "Uh-huh.", "Hmm...", "Um, uh", "Mmm", " . "] {
            assert_eq!(Told::new(&[sound]).voice(400).quiet(256).heard, [Heard::Speaking, Heard::Nothing], "{sound}");
        }
        for word in ["Yes.", "No", "Okay.", "Um, yes.", "Huh?", "49"] {
            assert_eq!(Told::new(&[word]).voice(400).quiet(2048).heard, [Heard::Speaking, paused(word), said(word)], "{word}");
        }
    }

    #[test]
    fn a_long_turn_is_heard_in_parts_and_joined() {
        let told = Told::new(&["One", "two", "three", "four."]);
        let told = told.voice(6000).quiet(400).voice(6000).quiet(400).voice(9000).quiet(2048);
        assert_eq!(told.heard, [Heard::Speaking, paused("One"), paused("One two"), paused("One two three four."), said("One two three four.")]);
        assert!(told.jobs.iter().all(|length| *length <= LONGEST), "{:?}", told.jobs);
    }

    #[test]
    fn a_long_stretch_is_cut_at_its_breath() {
        let at = |seconds: f32| (seconds * EAR_RATE as f32) as usize;
        let mut clip = vec![0.3; at(8.0)];
        clip[at(1.0)..at(1.3)].fill(0.0);
        clip[at(4.0)..at(4.15)].fill(0.0);
        clip[at(6.0)..at(6.05)].fill(0.0);
        assert!((at(4.0)..at(4.15)).contains(&quietest(&clip)));
    }

    #[test]
    fn a_turn_waits_for_the_words_of_every_part() {
        let mut turn = Turn::default();
        let mut jobs = vec![];
        for i in 0..windows(9000) + WAITS {
            jobs.extend(turn.window(&[0.3; WINDOW], i < windows(9000)).1);
        }
        let answer = |id, words: &str| Answer { id, words: words.into() };
        assert_eq!(jobs.len(), 2);
        assert_eq!(turn.answered(answer(jobs[1].id, "last.")), None);
        assert_eq!(turn.answered(answer(jobs[0].id, "First and")), Some(said("First and last.")));
    }

    #[test]
    fn an_answer_that_comes_after_they_carried_on_is_dropped() {
        let mut turn = Turn::default();
        let mut jobs = vec![];
        for (voice, count) in [(true, 30), (false, PAUSE), (true, 10)] {
            for _ in 0..count {
                jobs.extend(turn.window(&[0.0; WINDOW], voice).1);
            }
        }
        assert!(!turn.is_asking(jobs[0].id));
        assert_eq!(turn.answered(Answer { id: jobs[0].id, words: "Half".into() }), None);
    }
}
