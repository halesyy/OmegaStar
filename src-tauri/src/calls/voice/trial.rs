//! The real models end to end, as a call uses them: a line is spoken, sent through Opus as a phone sends it, and heard at
//! the pace it would arrive. Run it alone, on a quiet computer:
//! `VOICE_MODELS=<folder> cargo test --release --locked voice::trial -- --ignored --nocapture --test-threads 1`.
//! The folder is filled first when it is empty. `BUSY=1` keeps one processor thread busy meanwhile.

use super::turn::WINDOW;
use super::{Heard, ModelState, Models, Voice, EAR_RATE, VOICE_RATE};
use crate::calls::talk::{AFTER_ANYTHING_ELSE, AFTER_A_GOODBYE, AFTER_A_QUESTION, ONE_MOMENT};
use crate::model::{employee_voice, employee_voices};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Sound for one line, and what it should be heard as.
struct Line {
    name: &'static str,
    pcm: Vec<f32>,
    /// Any of these is right, in one turn or two; none of them means nothing should be said. `...` stands for any words.
    words: &'static [&'static str],
}

/// The models in `VOICE_MODELS`, fetched when they are not there.
async fn models() -> Models {
    let models = Models::new(std::env::var("VOICE_MODELS").expect("VOICE_MODELS, a folder for the models").into());
    if models.state() != ModelState::Ready {
        let started = Instant::now();
        models.fetch();
        let end = models.subscribe().wait_for(|s| !matches!(s, ModelState::Fetching { .. })).await.unwrap().clone();
        println!("fetched in {:.0?}: {end:?}", started.elapsed());
    }
    models
}

/// Everything `voice` says for `text`, and how long the first sound took.
fn say(voice: &Arc<dyn Voice>, text: &str) -> (Vec<f32>, Duration) {
    let (mut pcm, started, mut first) = (vec![], Instant::now(), None);
    voice
        .speak(text, &mut |piece| {
            first.get_or_insert_with(|| started.elapsed());
            pcm.extend_from_slice(piece);
            true
        })
        .unwrap();
    (pcm, first.unwrap())
}

/// `pcm` at the ear's rate, filtered so nothing above it folds back.
fn for_the_ear(pcm: &[f32]) -> Vec<f32> {
    let ratio = f64::from(VOICE_RATE) / f64::from(EAR_RATE);
    let sinc = |x: f64| if x.abs() < 1e-9 { 1.0 } else { (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x) };
    let at = |i: usize| {
        let centre = i as f64 * ratio;
        let near = (centre as usize).saturating_sub(24)..pcm.len().min(centre as usize + 25);
        near.map(|k| {
            let d = centre - k as f64;
            f64::from(pcm[k]) * sinc(d / ratio) / ratio * (0.5 + 0.5 * (std::f64::consts::PI * d / 25.0).cos())
        })
        .sum::<f64>() as f32
    };
    (0..(pcm.len() as f64 / ratio) as usize).map(at).collect()
}

/// The same noise every time, as loud as `loudness`.
fn noise(samples: usize, loudness: f32) -> Vec<f32> {
    let mut seed = 0x2545_f491u32;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as f32 / u32::MAX as f32 * 2.0 - 1.0
    };
    (0..samples).map(|_| next() * loudness * 1.73).collect()
}

/// `pcm` as it leaves the phone and arrives: 20 ms Opus packets at 24 kbit/s.
fn over_the_air(pcm: &[f32]) -> Vec<f32> {
    let mut encoder = opus::Encoder::new(EAR_RATE, opus::Channels::Mono, opus::Application::Voip).unwrap();
    encoder.set_bitrate(opus::Bitrate::Bits(24_000)).unwrap();
    let mut decoder = opus::Decoder::new(EAR_RATE, opus::Channels::Mono).unwrap();
    let mut out = vec![];
    for packet in pcm.as_chunks::<320>().0 {
        let sent = encoder.encode_vec_float(packet, 1500).unwrap();
        let mut heard = [0f32; 320];
        let n = decoder.decode_float(&sent, &mut heard, false).unwrap();
        out.extend_from_slice(&heard[..n]);
    }
    out
}

/// The lines, each with a second of a quiet room before and three after.
fn lines(voice: &Arc<dyn Voice>) -> Vec<Line> {
    let line = |name, pcm: Vec<f32>, words| {
        let mut room = noise(pcm.len() + 4 * EAR_RATE as usize, 0.0008);
        room[EAR_RATE as usize..].iter_mut().zip(&pcm).for_each(|(r, v)| *r += v);
        Line { name, pcm: room, words }
    };
    let said = |text| for_the_ear(&say(voice, text).0);
    // Two lines joined, since silence put inside one would cut a word. A pause this long makes two turns, and Parakeet
    // may add a word or two to the first, so the trial asks only for the words on both sides.
    let paused = [said("If the build is green,"), vec![0.0; EAR_RATE as usize * 8 / 10], said("ship it tonight.")].concat();
    let quiet = said("Leave it until the morning.").iter().map(|v| v * 0.08).collect();
    let mut noisy = said("Send the invoice to the new customer.");
    let hiss = noise(noisy.len(), 0.015);
    noisy.iter_mut().zip(&hiss).for_each(|(v, n)| *v += n);
    let echo = said("The site has been down for ten minutes.").iter().map(|v| v * 0.01).collect();
    let cough = noise(3200, 0.25).iter().enumerate().map(|(i, v)| v * (-(i as f32) / 900.0).exp()).collect::<Vec<_>>();
    vec![
        line("yes", said("Yes."), &["yes"]),
        line("no", said("No."), &["no"]),
        line("okay, go", said("Okay, go ahead."), &["okay go ahead", "ok go ahead"]),
        line("a number", said("It should be 49 dollars."), &["it should be 49", "it should be 49 dollars", "it should be forty nine dollars"]),
        line("a name", said("Ask Marcus to call me back."), &["ask marcus to call me back"]),
        line("a pause", paused, &["if the build is green ... ship it tonight"]),
        line("a question", said("What time does the store close today?"), &["what time does the store close today"]),
        line("two sentences", said("Don't restart it yet. First, tell me what the logs say."), &["dont restart it yet first tell me what the logs say"]),
        line("a quiet voice", quiet, &["leave it until the morning"]),
        line("in noise", noisy, &["send the invoice to the new customer"]),
        line("mm-hm", said("Mm-hmm."), &[]),
        line("a cough", [cough.clone(), vec![0.0; 6400], cough].concat(), &[]),
        line("a faint echo", echo, &[]),
        line("a quiet room", vec![0.0; 16_000], &[]),
    ]
}

/// Whether `said` is `words`, where `...` stands for any words or none.
fn is_right(said: &str, words: &str) -> bool {
    words.split_once(" ... ").map_or(said == words, |(start, end)| said.starts_with(start) && said.ends_with(end))
}

/// `words` without capitals, punctuation or money signs.
fn plain(words: &str) -> String {
    let kept: String = words.to_lowercase().chars().filter(|c| c.is_alphanumeric() || c.is_whitespace()).collect();
    kept.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The app's memory now and that of the voice's process, in megabytes, where Linux tells them.
fn memory() -> (u64, u64) {
    let read = |id: &str, file: &str| std::fs::read_to_string(format!("/proc/{id}/{file}")).ok();
    let of = |id: &str| read(id, "statm").and_then(|s| s.split(' ').nth(1)?.parse::<u64>().ok()).unwrap_or(0) * 4096 / 1_000_000;
    let ours = format!("PPid:\t{}", std::process::id());
    let all = std::fs::read_dir("/proc").into_iter().flatten().filter_map(|e| e.ok()?.file_name().into_string().ok());
    (of("self"), all.filter(|id| read(id, "status").is_some_and(|s| s.lines().any(|l| l == ours))).map(|id| of(&id)).sum())
}

/// The middle and the worst of `times`, in milliseconds.
fn middle_and_worst(times: &mut [f64]) -> (f64, f64) {
    times.sort_by(f64::total_cmp);
    (times[times.len() / 2], times[times.len() - 1])
}

/// Plays `line` to a fresh ear at the pace of a call and gives all it noticed, and how long after the last sound.
fn play(voice: &Arc<dyn Voice>, line: &Line) -> Vec<(Heard, f64)> {
    let pcm = over_the_air(&line.pcm);
    let last = line.pcm[..line.pcm.len() - 2 * EAR_RATE as usize].iter().rposition(|v| v.abs() > 0.01).unwrap_or(0);
    let mut ear = voice.ear();
    let (started, mut noticed) = (Instant::now(), vec![]);
    for (i, frame) in pcm.chunks(960).enumerate() {
        let arrives = Duration::from_millis(60 * (i as u64 + 1));
        std::thread::sleep(arrives.saturating_sub(started.elapsed()));
        for heard in ear.hear(frame) {
            noticed.push((heard, started.elapsed().as_secs_f64() * 1000.0 - last as f64 / 16.0));
        }
    }
    noticed
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the models: VOICE_MODELS=<folder> cargo test --release --locked voice::trial -- --ignored --nocapture --test-threads 1"]
async fn a_call_is_heard_and_answered_in_time() {
    if std::env::var_os("BUSY").is_some() {
        std::thread::spawn(|| loop {
            std::hint::spin_loop();
        });
    }
    let models = models().await;
    println!("memory of the app and the voice before loading: {:?} MB", memory());
    for _ in 0..2 {
        let started = Instant::now();
        drop(models.load(employee_voice(None).id).await.unwrap());
        println!("loaded and warm in {:.0?}", started.elapsed());
    }
    let voice = models.load(employee_voice(None).id).await.unwrap();
    println!("memory with the models loaded: {:?} MB", memory());
    let wrong = tokio::task::spawn_blocking(move || {
        let lines = lines(&voice);
        let (mut waits, mut firsts, mut wrong) = (vec![], vec![], 0);
        for run in 1..=3 {
            for line in &lines {
                let noticed = play(&voice, line);
                let said: Vec<_> = noticed.iter().filter_map(|(h, at)| if let Heard::Said(words) = h { Some((words, at)) } else { None }).collect();
                let right = match line.words {
                    [] => said.is_empty(),
                    words => {
                        let said = plain(&said.iter().map(|(words, _)| words.as_str()).collect::<Vec<_>>().join(" "));
                        words.iter().any(|words| is_right(&said, words))
                    }
                };
                if let ([.., (_, at)], true) = (&said[..], !line.words.is_empty()) {
                    waits.push(**at);
                }
                wrong += usize::from(!right);
                println!("run {run} {:<14} {} {:?}", line.name, if right { "right" } else { "WRONG" }, noticed.iter().map(|(h, at)| format!("{h:?} at {at:.0} ms")).collect::<Vec<_>>());
            }
            for text in ["Got it.", "The site is back up, and nothing was lost.", "Do you want me to merge PR #12 now, or wait until the morning?"] {
                firsts.push(say(&voice, text).1.as_secs_f64() * 1000.0);
            }
        }
        println!("the last word to the words in hand: median and worst {:.0?} ms", middle_and_worst(&mut waits));
        println!("a reply to its first sound: median and worst {:.0?} ms", middle_and_worst(&mut firsts));
        println!("memory after the calls: {:?} MB", memory());
        wrong
    });
    let wrong = wrong.await.unwrap();
    println!("memory once the voice is let go: {:?} MB", memory());
    assert_eq!(memory().1, 0, "its process is gone");
    assert_eq!(wrong, 0, "lines heard wrong");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the models: VOICE_MODELS=<folder> cargo test --release --locked voice::trial -- --ignored --nocapture --test-threads 1"]
async fn long_turns_and_long_silences_are_kept_in_bounds() {
    let voice = models().await.load(employee_voice(None).id).await.unwrap();
    tokio::task::spawn_blocking(move || {
        let text = "The first thing to know is that the server went down at nine, and nobody noticed for an hour. ";
        let one = for_the_ear(&say(&voice, text).0);
        // Said over and over with hardly a pause.
        for (times, name) in [(3, "a long turn"), (14, "a turn of over a minute")] {
            let pcm = [one.repeat(times), vec![0.0; 3 * EAR_RATE as usize]].concat();
            let seconds = pcm.len() / EAR_RATE as usize - 3;
            let noticed = play(&voice, &Line { name, pcm, words: &[] });
            let [(Heard::Speaking, _), (Heard::Said(words), at)] = &noticed[..] else { panic!("not one turn: {noticed:?}") };
            println!("{name}, {seconds} s: the words {at:.0} ms after the last, memory {:?} MB: {words:?}", memory());
            assert_eq!(plain(words).replace('9', "nine"), vec![plain(text); times].join(" "));
        }

        let mut ear = voice.ear();
        let before = memory();
        let started = Instant::now();
        let room = noise(WINDOW * 100, 0.0008);
        for _ in 0..600 {
            assert!(ear.hear(&room).is_empty());
        }
        println!("{} quiet minutes in {:.1?}: memory from {before:?} to {:?} MB", 600 * room.len() / EAR_RATE as usize / 60, started.elapsed(), memory());
        assert!(memory().1 < before.1 + 20);
    })
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the models: VOICE_MODELS=<folder> cargo test --release --locked voice::trial -- --ignored --nocapture --test-threads 1"]
async fn lines_are_whole_even_and_stop_when_told() {
    let voice = models().await.load(employee_voice(None).id).await.unwrap();
    tokio::task::spawn_blocking(move || {
        let mut levels = vec![];
        let texts = [
            "Hi.",
            "It costs $49 now.",
            "Meet at 3:15 pm.",
            "PR #12 is ready, e.g. the tests pass.",
            "See https://example.com/a/b for more.",
            "Tell Sam I owe him one.",
            "**Three things:**\n- the build is green\n- the tests pass\n- it is ready to ship",
            "It was a long day, so let me go through it in order, starting with the site, which went down at nine this morning because its certificate had run out, and then the mail, which was late for an hour, and then the shop, where two orders came through twice and I paid both of them back.",
        ];
        for text in texts.into_iter().chain(AFTER_A_QUESTION).chain(AFTER_ANYTHING_ELSE).chain([AFTER_A_GOODBYE, ONE_MOMENT]) {
            let (pcm, first) = say(&voice, text);
            let peak = pcm.iter().fold(0f32, |a, v| a.max(v.abs()));
            levels.push(peak);
            let mut ear = voice.ear();
            let heard: Vec<_> = for_the_ear(&[pcm.clone(), vec![0.0; 240_000]].concat())
                .chunks(960)
                .flat_map(|frame| {
                    std::thread::sleep(Duration::from_millis(20));
                    ear.hear(frame)
                })
                .filter(|h| matches!(h, Heard::Said(_)))
                .collect();
            println!("{text:?}\n  {:.2} s, first sound {first:.0?}, peak {peak:.2}, first and last step {:.3}: {heard:?}", pcm.len() as f32 / VOICE_RATE as f32, pcm[0].abs().max(pcm[pcm.len() - 1].abs()));
        }
        let (low, high) = levels.iter().fold((1f32, 0f32), |(l, h), v| (l.min(*v), h.max(*v)));
        println!("peaks from {low:.2} to {high:.2}: {:.1} dB apart", 20.0 * (high / low).log10());
        assert!(high < 1.0);

        let (mut pieces, started) = (0, Instant::now());
        voice
            .speak("This line is much longer than the time it is given before the person on the phone starts to talk over it.", &mut |_| {
                pieces += 1;
                pieces < 3
            })
            .unwrap();
        println!("stopped after {pieces} pieces in {:.0?}", started.elapsed());
        assert_eq!(pieces, 3);
    })
    .await
    .unwrap();
}

/// What each voice says in its trial: things a colleague says on a call, one with a time and a number. The time is one
/// the ear writes right: it writes 9:40 as "nine hundred forty", whoever says it.
const SAID: [&str; 3] = [
    "The store went down at 10:30 this morning, and 12 orders did not go through.",
    "We have had three complaints since Friday, and I have answered all of them.",
    "The new page is ready, and every test passed. Shall I put it live tonight?",
];
/// What the app plays when you listen to a voice before picking it.
const SAMPLE: &str = "Hi, it's me. Have you got a minute?";

/// How loud the speech in `pcm` is, its pauses left out, in decibels under the loudest there is.
fn loudness(pcm: &[f32]) -> f32 {
    let blocks = pcm.chunks(480).map(|b| b.iter().map(|v| v * v).sum::<f32>() / b.len() as f32).filter(|power| *power > 1e-4);
    let (sum, count) = blocks.fold((0.0, 0), |(sum, count), power| (sum + power, count + 1));
    10.0 * (sum / count.max(1) as f32).log10()
}

/// Writes `pcm` to `path` as a WAV file of 16-bit samples.
fn save(path: &std::path::Path, pcm: &[f32]) {
    let (size, rate) = (2 * pcm.len() as u32, VOICE_RATE);
    let mut wav = [&b"RIFF"[..], &(36 + size).to_le_bytes(), b"WAVEfmt ", &16u32.to_le_bytes(), &[1, 0, 1, 0]].concat();
    wav.extend([&rate.to_le_bytes()[..], &(2 * rate).to_le_bytes(), &[2, 0, 16, 0], b"data", &size.to_le_bytes()].concat());
    wav.extend(pcm.iter().flat_map(|v| ((v * 32767.0) as i16).to_le_bytes()));
    std::fs::write(path, wav).unwrap();
}

/// Each voice says every line three times, and the ear has to hear each word. `VOICE_SAMPLES=<folder>` keeps what it
/// said for `SAMPLE`, to make the files in `src/assets/voices` from.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the models: VOICE_MODELS=<folder> cargo test --release --locked voice::trial -- --ignored --nocapture --test-threads 1"]
async fn every_voice_says_every_word() {
    let models = models().await;
    let samples = std::env::var_os("VOICE_SAMPLES").map(std::path::PathBuf::from);
    let mut wrong = vec![];
    for id in employee_voices().iter().map(|v| v.id) {
        let voice = models.load(id).await.unwrap();
        let samples = samples.clone();
        let heard = tokio::task::spawn_blocking(move || {
            let said: Vec<_> = (1..=3).flat_map(|time| SAID.into_iter().chain([SAMPLE]).map(move |text| (time, text))).map(|(time, text)| (time, text, say(&voice, text).0)).collect();
            std::thread::scope(|threads| {
                let hearing = |(time, text, pcm): &(i32, &'static str, Vec<f32>)| {
                    let line = Line { name: text, pcm: [for_the_ear(pcm), vec![0.0; 3 * EAR_RATE as usize]].concat(), words: &[] };
                    let words: Vec<_> = play(&voice, &line).into_iter().filter_map(|(h, _)| if let Heard::Said(words) = h { Some(words) } else { None }).collect();
                    // The ear writes a number as figures or as words, and "tonight" as one word or two.
                    let same = |text: &str| plain(&text.replace("10:30", "ten thirty").replace("12", "twelve")).replace(' ', "");
                    let right = same(&words.join(" ")) == same(text);
                    let seconds = pcm.len() as f32 / VOICE_RATE as f32;
                    let pace = 60.0 * text.split(' ').count() as f32 / seconds;
                    println!("{id:<12} {time} {} {seconds:.2} s, {pace:.0} words a minute, {:.1} dB: {}", if right { "right" } else { "WRONG" }, loudness(pcm), words.join(" "));
                    if let (Some(folder), true) = (&samples, *text == SAMPLE) {
                        save(&folder.join(format!("{id}-{time}.wav")), pcm);
                    }
                    (!right).then(|| format!("{id}: {}", words.join(" ")))
                };
                let threads: Vec<_> = said.iter().map(|one| threads.spawn(move || hearing(one))).collect();
                threads.into_iter().filter_map(|t| t.join().unwrap()).collect::<Vec<_>>()
            })
        });
        wrong.extend(heard.await.unwrap());
    }
    assert!(wrong.is_empty(), "heard wrong: {wrong:#?}");
}
