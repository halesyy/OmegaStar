//! A call's sound: what an employee says, coded and sent at the pace it is heard, and what you say, made whole again
//! for the ear.

use super::priority;
use super::room::{Sound, MAX_PACKETS};
use super::voice::{Ear, Heard, Voice, EAR_RATE, VOICE_RATE};
use crate::error::{AppError, Result};
use crate::log::log;
use opus::{Application, Bitrate, Channels, Decoder, Encoder, Signal};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};
use tokio::time::Instant;

/// How long one Opus packet lasts.
const PACKET: Duration = Duration::from_millis(20);
const VOICE_PACKET: usize = VOICE_RATE as usize / 50;
const EAR_PACKET: usize = EAR_RATE as usize / 50;
/// The bits a second of an employee's speech.
const VOICE_BITS: i32 = 32_000;
/// The largest packet Opus makes.
const MAX_PACKET_BYTES: usize = 1275;
/// The most sound sent before the phone can have played it, so a cut leaves little behind.
const AHEAD: Duration = Duration::from_millis(300);
/// How long sound takes to reach your ear once it is sent: the way there and the phone's own buffer.
const LAG: Duration = Duration::from_millis(120);
/// The longest gap filled with a guess at the lost sound, in packets. A longer one is silence.
const MAX_GUESSED: usize = 5;
/// The longest gap filled at all, in packets, however far the phone's numbering jumps.
const MAX_FILLED: usize = 100;

/// A sentence for the voice, in the order it is spoken.
struct Line {
    n: u32,
    text: String,
    /// The cut it was sent after: a later one drops it.
    cut: u64,
}

/// What the voice made of a sentence.
#[derive(Debug, PartialEq)]
pub enum Made {
    /// The next 20 ms of sentence `n`.
    Packet { n: u32, packet: Vec<u8> },
    /// Sentence `n` has no more sound.
    Whole { n: u32 },
}

/// Turns sentences into sound on a thread of its own, one after another.
pub struct Speaker {
    lines: mpsc::Sender<Line>,
    made: UnboundedReceiver<(u64, Made)>,
    cut: Arc<AtomicU64>,
}

impl Speaker {
    /// It ends when it is dropped.
    pub fn start(voice: Arc<dyn Voice>) -> Result<Speaker> {
        let mut coder = Coder::new()?;
        let (lines, rx) = mpsc::channel::<Line>();
        let (tx, made) = unbounded_channel();
        let cut = Arc::new(AtomicU64::new(0));
        let now = cut.clone();
        std::thread::Builder::new()
            .name("call-voice".into())
            .spawn(move || {
                priority::raise();
                while let Ok(line) = rx.recv() {
                    let wanted = || now.load(Ordering::SeqCst) == line.cut && !tx.is_closed();
                    if !wanted() {
                        continue;
                    }
                    let spoken = voice.speak(&line.text, &mut |pcm| {
                        coder.add(pcm, |packet| {
                            let _ = tx.send((line.cut, Made::Packet { n: line.n, packet }));
                        });
                        wanted()
                    });
                    if let Err(e) = spoken {
                        log!("call: a sentence could not be spoken: {}", e.message);
                    }
                    coder.end(|packet| {
                        let _ = tx.send((line.cut, Made::Packet { n: line.n, packet }));
                    });
                    let _ = tx.send((line.cut, Made::Whole { n: line.n }));
                }
            })
            .map_err(|e| AppError::internal(format!("the voice could not start: {e}")))?;
        Ok(Speaker { lines, made, cut })
    }

    /// Speaks `text` as sentence `n`, after those before it.
    pub fn speak(&self, n: u32, text: String) {
        let _ = self.lines.send(Line { n, text, cut: self.cut.load(Ordering::SeqCst) });
    }

    /// Stops at once, dropping every sentence sent so far.
    pub fn cut(&self) {
        self.cut.fetch_add(1, Ordering::SeqCst);
    }

    /// What the voice makes next, leaving out what a cut dropped. `None` once its thread has gone.
    pub async fn made(&mut self) -> Option<Made> {
        loop {
            let (cut, made) = self.made.recv().await?;
            if cut == self.cut.load(Ordering::SeqCst) {
                return Some(made);
            }
        }
    }
}

/// Codes speech into 20 ms packets.
struct Coder {
    encoder: Encoder,
    /// Sound short of a packet.
    rest: Vec<f32>,
}

impl Coder {
    fn new() -> Result<Coder> {
        let encoder = Encoder::new(VOICE_RATE, Channels::Mono, Application::Voip).and_then(|mut e| {
            e.set_bitrate(Bitrate::Bits(VOICE_BITS))?;
            e.set_signal(Signal::Voice)?;
            Ok(e)
        });
        Ok(Coder { encoder: encoder.map_err(|e| AppError::internal(format!("the call's sound could not start: {e}")))?, rest: vec![] })
    }

    /// Takes the next sound, and gives `out` each packet it fills.
    fn add(&mut self, pcm: &[f32], mut out: impl FnMut(Vec<u8>)) {
        self.rest.extend_from_slice(pcm);
        let whole = self.rest.len() / VOICE_PACKET * VOICE_PACKET;
        for block in self.rest[..whole].chunks(VOICE_PACKET) {
            match self.encoder.encode_vec_float(block, MAX_PACKET_BYTES) {
                Ok(packet) => out(packet),
                Err(e) => log!("call: 20 ms of speech could not be coded: {e}"),
            }
        }
        self.rest.drain(..whole);
    }

    /// Gives the last sound, filled up with silence to a whole packet.
    fn end(&mut self, out: impl FnMut(Vec<u8>)) {
        if !self.rest.is_empty() {
            let missing = VOICE_PACKET - self.rest.len();
            self.add(&vec![0.0; missing], out);
        }
    }
}

/// A sentence's sound, as the player holds it.
struct Track {
    n: u32,
    /// The packets not sent yet.
    packets: VecDeque<Vec<u8>>,
    /// How many packets there have been.
    made: u32,
    /// The voice has made all of it.
    whole: bool,
    /// When you start to hear it, once its first sound is sent, and when it ends, once its last is.
    starts: Option<Instant>,
    ends: Option<Instant>,
}

/// How much of a sentence was heard when it was cut.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cut {
    pub n: u32,
    pub heard: Duration,
    /// How long all of it is, once the voice had made it whole.
    pub of: Option<Duration>,
}

/// What the player has for the phone.
#[derive(Debug, PartialEq)]
pub struct Play {
    /// The sentence this is the first sound of.
    pub starts: Option<u32>,
    pub sound: Sound,
}

/// Sends an employee's sound at the pace it plays, never more than `AHEAD` of it, and knows what was really heard.
#[derive(Default)]
pub struct Player {
    /// The sentences not yet heard to their end, in order.
    tracks: VecDeque<Track>,
    /// When all that was sent has played.
    plays_until: Option<Instant>,
    seq: u32,
}

impl Player {
    /// Adds what the voice made.
    pub fn add(&mut self, made: Made) {
        let (Made::Packet { n, .. } | Made::Whole { n }) = made;
        if self.tracks.back().is_none_or(|t| t.n != n) {
            self.tracks.push_back(Track { n, packets: VecDeque::new(), made: 0, whole: false, starts: None, ends: None });
        }
        let track = self.tracks.back_mut().expect("just added");
        match made {
            Made::Packet { packet, .. } => {
                track.packets.push_back(packet);
                track.made += 1;
            }
            Made::Whole { .. } => track.whole = true,
        }
    }

    /// When there is something to do next: a frame to send, or a sentence heard to its end.
    pub fn next_at(&self, now: Instant) -> Option<Instant> {
        let send = self.tracks.iter().find(|t| t.ends.is_none()).and_then(|t| self.due(t, now));
        send.into_iter().chain(self.tracks.front().and_then(|t| t.ends)).min()
    }

    /// When `track`'s next frame may go. A short frame waits for the voice, until the phone is about to run dry.
    fn due(&self, track: &Track, now: Instant) -> Option<Instant> {
        let before_dry = |by: Duration| self.plays_until.and_then(|at| at.checked_sub(by)).map_or(now, |at| at.max(now));
        if track.packets.len() >= MAX_PACKETS || track.whole {
            Some(before_dry(AHEAD - PACKET * MAX_PACKETS as u32))
        } else if track.packets.is_empty() {
            None
        } else {
            Some(before_dry(PACKET * 2))
        }
    }

    /// The next frame, when one may go now.
    pub fn play(&mut self, now: Instant) -> Option<Play> {
        loop {
            let at = self.tracks.iter().position(|t| t.ends.is_none())?;
            if self.due(&self.tracks[at], now)? > now {
                return None;
            }
            let track = &mut self.tracks[at];
            let count = track.packets.len().min(MAX_PACKETS);
            let packets: Vec<Vec<u8>> = track.packets.drain(..count).collect();
            let from = self.plays_until.map_or(now, |at| at.max(now));
            let until = from + PACKET * count as u32;
            let starts = track.starts.is_none().then_some(track.n);
            track.starts.get_or_insert(from + LAG);
            if track.whole && track.packets.is_empty() {
                track.ends = Some(until + LAG);
            }
            if count > 0 {
                self.plays_until = Some(until);
                let sound = Sound { seq: self.seq, packets };
                self.seq += 1;
                return Some(Play { starts, sound });
            }
        }
    }

    /// The next sentence heard to its end by `now`.
    pub fn heard(&mut self, now: Instant) -> Option<u32> {
        self.tracks.pop_front_if(|t| t.ends.is_some_and(|at| at <= now)).map(|t| t.n)
    }

    /// Drops everything not heard yet, and says how much of the first sentence of it was. `None` when nothing was sent.
    pub fn cut(&mut self, now: Instant) -> Option<Cut> {
        let cut = self.tracks.front().and_then(|t| {
            let sent = PACKET * (t.made - t.packets.len() as u32);
            Some(Cut { n: t.n, heard: now.saturating_duration_since(t.starts?).min(sent), of: t.whole.then(|| PACKET * t.made) })
        });
        self.tracks.clear();
        self.plays_until = None;
        cut
    }
}

/// A step the ear's thread takes.
#[derive(Clone, Debug, PartialEq)]
enum Step {
    Packet(Vec<u8>),
    /// 20 ms that never came, guessed from the sound before it.
    Guess,
    Silence,
}

/// Puts the phone's frames in order, filling what is missing.
#[derive(Default)]
struct Frames {
    next: Option<u32>,
}

impl Frames {
    /// The steps for `sound`. An old frame, or one that came twice, gives none.
    fn take(&mut self, sound: Sound) -> Vec<Step> {
        let missed = match self.next {
            Some(next) if sound.seq < next => return vec![],
            Some(next) => (sound.seq - next) as usize * MAX_PACKETS,
            None => 0,
        };
        self.next = Some(sound.seq.wrapping_add(1));
        let gap = if missed <= MAX_GUESSED { Step::Guess } else { Step::Silence };
        let mut steps = vec![gap; missed.min(MAX_FILLED)];
        steps.extend(sound.packets.into_iter().map(Step::Packet));
        steps
    }
}

/// Hands what you say to an ear, on a thread of its own.
pub struct Listener {
    steps: mpsc::Sender<Vec<Step>>,
    heard: UnboundedReceiver<Heard>,
    frames: Frames,
}

impl Listener {
    /// It ends when it is dropped.
    pub fn start(mut ear: Box<dyn Ear>) -> Result<Listener> {
        let mut decoder = Decoder::new(EAR_RATE, Channels::Mono).map_err(|e| AppError::internal(format!("the call's sound could not start: {e}")))?;
        let (steps, rx) = mpsc::channel::<Vec<Step>>();
        let (tx, heard) = unbounded_channel();
        std::thread::Builder::new()
            .name("call-ear".into())
            .spawn(move || {
                priority::raise();
                while let Ok(steps) = rx.recv() {
                    let mut pcm = Vec::with_capacity(steps.len() * EAR_PACKET);
                    for step in steps {
                        pcm.extend_from_slice(&decode(&mut decoder, &step));
                    }
                    for noticed in ear.hear(&pcm) {
                        if tx.send(noticed).is_err() {
                            return;
                        }
                    }
                }
            })
            .map_err(|e| AppError::internal(format!("the ear could not start: {e}")))?;
        Ok(Listener { steps, heard, frames: Frames::default() })
    }

    pub fn take(&mut self, sound: Sound) {
        let steps = self.frames.take(sound);
        if !steps.is_empty() {
            let _ = self.steps.send(steps);
        }
    }

    /// Hears `packets` packets of silence, for time in which nothing came.
    pub fn silence(&self, packets: usize) {
        let _ = self.steps.send(vec![Step::Silence; packets]);
    }

    /// Takes the phone's numbering afresh, as it joined again.
    pub fn restart(&mut self) {
        self.frames = Frames::default();
    }

    /// What the ear notices next. `None` once its thread has gone.
    pub async fn heard(&mut self) -> Option<Heard> {
        self.heard.recv().await
    }
}

/// The 20 ms of sound `step` stands for. A damaged packet is guessed at like a lost one.
fn decode(decoder: &mut Decoder, step: &Step) -> [f32; EAR_PACKET] {
    let mut pcm = [0.0; EAR_PACKET];
    let decoded = match step {
        Step::Packet(packet) if !packet.is_empty() => decoder.decode_float(packet, &mut pcm, false).or_else(|_| decoder.decode_float(&[], &mut pcm, false)),
        Step::Packet(_) | Step::Guess => decoder.decode_float(&[], &mut pcm, false),
        Step::Silence => Ok(0),
    };
    if decoded.is_err() {
        pcm = [0.0; EAR_PACKET];
    }
    pcm
}

/// Test voices, ears and phone sound, shared by the call's tests.
#[cfg(test)]
pub mod fakes {
    use super::*;

    /// The pitch a fake voice hums, and the one a fake ear takes for a person.
    const HUM: f32 = 220.0;

    /// `ms` of a hum at `rate` samples a second.
    pub fn hum(rate: u32, ms: u32) -> Vec<f32> {
        (0..rate * ms / 1000).map(|i| 0.4 * (std::f32::consts::TAU * HUM * i as f32 / rate as f32).sin()).collect()
    }

    /// A voice that hums 50 ms for each character, as fast as it can.
    pub struct Hummer {
        /// What the fake person says at each of their turns, in order.
        pub hears: std::sync::Mutex<VecDeque<Heard>>,
        /// The id of the voice it was last loaded as.
        pub loaded_as: std::sync::Mutex<String>,
    }

    impl Hummer {
        /// A voice whose ear hears each of `lines` in turn.
        pub fn hearing(lines: &[&str]) -> Arc<Hummer> {
            let hears = lines.iter().map(|l| if l.is_empty() { Heard::Nothing } else { Heard::Said(l.to_string()) }).collect();
            Arc::new(Hummer { hears: std::sync::Mutex::new(hears), loaded_as: Default::default() })
        }
    }

    impl Voice for Hummer {
        fn speak(&self, text: &str, out: &mut dyn FnMut(&[f32]) -> bool) -> Result<()> {
            for _ in text.chars() {
                if !out(&hum(VOICE_RATE, 50)) {
                    break;
                }
            }
            Ok(())
        }

        fn ear(&self) -> Box<dyn Ear> {
            Box::new(LevelEar { hears: std::mem::take(&mut self.hears.lock().unwrap()), loud: 0, quiet: 0, speaking: false })
        }
    }

    /// An ear that goes by how loud it is: 200 ms of sound is speaking, 200 ms of quiet a pause, and 400 ms ends a turn.
    struct LevelEar {
        hears: VecDeque<Heard>,
        loud: usize,
        quiet: usize,
        speaking: bool,
    }

    impl Ear for LevelEar {
        fn hear(&mut self, pcm: &[f32]) -> Vec<Heard> {
            let mut out = vec![];
            for block in pcm.chunks(EAR_PACKET) {
                let loud = block.iter().map(|s| s * s).sum::<f32>() / block.len() as f32 > 0.001;
                if loud {
                    self.loud += 1;
                    self.quiet = 0;
                } else {
                    self.quiet += 1;
                }
                if !self.speaking && self.loud >= 10 {
                    self.speaking = true;
                    out.push(Heard::Speaking);
                }
                if let (true, 10, Some(Heard::Said(words))) = (self.speaking, self.quiet, self.hears.front()) {
                    out.push(Heard::Paused(words.clone()));
                }
                if self.quiet >= 20 {
                    self.loud = 0;
                    if std::mem::take(&mut self.speaking) {
                        out.push(self.hears.pop_front().unwrap_or(Heard::Nothing));
                    }
                }
            }
            out
        }
    }

    /// The phone's coder: 16 kHz sound as frames of three packets.
    pub struct Mouth {
        encoder: Encoder,
        seq: u32,
    }

    impl Mouth {
        pub fn new() -> Mouth {
            let mut encoder = Encoder::new(EAR_RATE, Channels::Mono, Application::Voip).unwrap();
            encoder.set_bitrate(Bitrate::Bits(24_000)).unwrap();
            Mouth { encoder, seq: 0 }
        }

        /// The frames of `pcm`, which is a whole number of 60 ms.
        pub fn frames(&mut self, pcm: &[f32]) -> Vec<Sound> {
            pcm.chunks(EAR_PACKET * MAX_PACKETS)
                .map(|frame| {
                    let packets = frame.chunks(EAR_PACKET).map(|p| self.encoder.encode_vec_float(p, MAX_PACKET_BYTES).unwrap()).collect();
                    self.seq += 1;
                    Sound { seq: self.seq - 1, packets }
                })
                .collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fakes::*;
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    /// Adds sentence `n`, `packets` long, to `player`, whole or still being made.
    fn add(player: &mut Player, n: u32, packets: u32, whole: bool) {
        for _ in 0..packets {
            player.add(Made::Packet { n, packet: vec![n as u8; 40] });
        }
        if whole {
            player.add(Made::Whole { n });
        }
    }

    /// What happened, each with its time in milliseconds.
    type Timed<T> = Vec<(u128, T)>;

    /// What `player` sent and the sentences heard, waking when it asks to. Every time is in milliseconds after `t0`.
    fn run(player: &mut Player, t0: Instant, from: u64, to: u64) -> (Timed<Play>, Timed<u32>) {
        let (mut sent, mut heard) = (vec![], vec![]);
        let mut now = t0 + MS * from as u32;
        while now <= t0 + MS * to as u32 {
            let at = (now - t0).as_millis();
            heard.extend(std::iter::from_fn(|| player.heard(now)).map(|n| (at, n)));
            sent.extend(std::iter::from_fn(|| player.play(now)).map(|p| (at, p)));
            match player.next_at(now) {
                Some(next) => now = next.max(now + MS),
                None => break,
            }
        }
        (sent, heard)
    }

    #[test]
    fn sound_goes_out_at_the_pace_it_plays_and_never_far_ahead() {
        let t0 = Instant::now();
        let mut player = Player::default();
        add(&mut player, 1, 50, true); // a second
        add(&mut player, 2, 25, true); // half a second
        let (sent, heard) = run(&mut player, t0, 0, 5000);

        let mut packets = 0;
        for (at, play) in &sent {
            packets += play.sound.packets.len() as u128;
            assert!(packets * 20 <= at + 300, "{packets} packets sent by {at} ms");
        }
        assert_eq!(packets, 75);
        assert!(sent.iter().enumerate().all(|(i, (_, p))| p.sound.seq == i as u32));
        let starts: Vec<(usize, u32)> = sent.iter().enumerate().filter_map(|(i, (_, p))| Some((i, p.starts?))).collect();
        assert_eq!(starts, [(0, 1), (17, 2)], "no frame holds two sentences");
        assert_eq!(heard, [(1120, 1), (1620, 2)], "heard once it has reached the ear, not when it was sent");
        assert_eq!(player.cut(t0 + MS * 5000), None);
    }

    #[test]
    fn a_short_frame_waits_for_the_voice_until_the_phone_would_run_dry() {
        let t0 = Instant::now();
        let mut player = Player::default();
        add(&mut player, 1, 4, false);
        let (sent, _) = run(&mut player, t0, 0, 1000);
        assert_eq!(sent.iter().map(|(at, p)| (*at, p.sound.packets.len())).collect::<Vec<_>>(), [(0, 3), (20, 1)]);
        assert_eq!(player.next_at(t0 + MS * 100), None, "nothing to send until the voice makes more");
    }

    #[test]
    fn a_cut_says_how_much_of_the_sentence_was_heard() {
        let t0 = Instant::now();
        let mut player = Player::default();
        add(&mut player, 1, 10, true);
        add(&mut player, 2, 100, true);
        add(&mut player, 3, 100, true);
        let (_, heard) = run(&mut player, t0, 0, 1000);
        assert_eq!(heard, [(320, 1)]);
        assert_eq!(player.cut(t0 + MS * 1000), Some(Cut { n: 2, heard: MS * 680, of: Some(MS * 2000) }));
        assert_eq!((player.next_at(t0 + MS * 1000), player.cut(t0 + MS * 1000)), (None, None), "the rest is dropped");

        add(&mut player, 4, 5, false);
        run(&mut player, t0, 1100, 1300);
        assert_eq!(player.cut(t0 + MS * 5000), Some(Cut { n: 4, heard: MS * 100, of: None }), "no more than was sent, and its length not known yet");
    }

    #[test]
    fn missing_frames_are_guessed_at_when_few_and_silent_when_many() {
        let sound = |seq| Sound { seq, packets: vec![vec![seq as u8]; 2] };
        let packets = |seq: u32| vec![Step::Packet(vec![seq as u8]); 2];
        let mut frames = Frames::default();
        assert_eq!(frames.take(sound(7)), packets(7), "the first one is where it starts");
        assert_eq!(frames.take(sound(8)), packets(8));
        assert_eq!(frames.take(sound(8)), vec![], "it came twice");
        assert_eq!(frames.take(sound(10)), [vec![Step::Guess; 3], packets(10)].concat());
        assert_eq!(frames.take(sound(14)), [vec![Step::Silence; 9], packets(14)].concat());
        assert_eq!(frames.take(sound(4_000_000_000)).len(), MAX_FILLED + 2, "a wild number fills two seconds at most");
    }

    #[tokio::test]
    async fn a_voice_through_the_phone_and_back_is_heard_and_a_cut_drops_what_was_made() {
        let voice = Hummer::hearing(&["Ship it."]);
        let mut speaker = Speaker::start(voice.clone()).unwrap();
        speaker.speak(1, "Hello, Zoë".into());
        let mut packets = 0;
        loop {
            match speaker.made().await.unwrap() {
                Made::Packet { n: 1, packet } => {
                    assert!(packet.len() < 200, "20 ms at 32 kbit/s is about 80 bytes, not {}", packet.len());
                    packets += 1;
                }
                made => break assert_eq!(made, Made::Whole { n: 1 }),
            }
        }
        assert_eq!(packets, 25, "half a second");
        speaker.speak(2, "Never heard. ".repeat(50));
        speaker.cut();
        speaker.speak(3, "Me".into());
        assert!(matches!(speaker.made().await, Some(Made::Packet { n: 3, .. })));

        let mut listener = Listener::start(voice.ear()).unwrap();
        let mut mouth = Mouth::new();
        for (i, frame) in mouth.frames(&hum(EAR_RATE, 600)).into_iter().enumerate() {
            if i != 4 {
                listener.take(frame); // one is lost on the way
            }
        }
        listener.take(Sound { seq: 10, packets: vec![vec![0xff; 3], vec![]] });
        listener.silence(30);
        assert_eq!(listener.heard().await, Some(Heard::Speaking));
        assert_eq!(listener.heard().await, Some(Heard::Paused("Ship it.".into())));
        assert_eq!(listener.heard().await, Some(Heard::Said("Ship it.".into())));
    }
}
