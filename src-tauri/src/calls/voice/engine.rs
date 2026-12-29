//! The models at work. Parakeet finds the words, Silero and Smart Turn follow the turn, and Phonon speaks. All of them
//! run on the processor, on ONNX Runtime but for Phonon.

use super::models::{DECODER, ENCODER, JOINER, SPEECH, SPEECH_CONFIG, SPEECH_TOKENS, TURN_END, VOICES, WORD_LIST};
use super::spectrum::{Spectrum, BANDS, FRAMES};
use super::spoken::{parts, spoken, Trim};
use super::turn::{Answer, Job, Turn, WINDOW};
use super::{Ear, Heard, Voice, EAR_RATE};
use crate::calls::priority;
use crate::error::{AppError, Result};
use crate::log::log;
use crate::model::employee_voice;
use ort::environment::Environment;
use ort::session::Session;
use ort::value::TensorRef;
use ptts::checkpoint::read_config;
use ptts::comp::{CompressorConfig, GainConfig, LimiterConfig, ModuleConfig};
use ptts::preprocess::Lang;
use ptts::synth::{DeviceKind, Quant, Synth, SynthBuilder};
use sherpa_onnx::{OfflineRecognizer, OfflineRecognizerConfig, OfflineTransducerModelConfig};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock, PoisonError};
use std::time::Instant;
use xn::threadpool::PoolConfig;

/// Every model, loaded.
pub(super) struct Engine {
    listener: Arc<Listener>,
    speaker: Synth,
}

/// The models that listen, shared by every ear.
struct Listener {
    words: OfflineRecognizer,
    turn_end: Mutex<Session>,
    voices: Mutex<Session>,
    spectrum: Spectrum,
}

/// Any model's failure to start, as one error.
fn failed(e: impl std::fmt::Display) -> AppError {
    AppError::internal(format!("the voice models did not start: {e}"))
}

impl Engine {
    /// Loads the models in `dir`, to speak in the voice of id `voice`, and runs each once: a first run is slow.
    pub(super) fn load(dir: &Path, voice: &str) -> Result<Self> {
        let engine = Self { listener: Arc::new(priority::raise_started(|| Listener::load(dir))?), speaker: speaker(dir, voice)? };
        engine.listener.voice(&mut Hearing::default(), &[0.0; WINDOW])?;
        engine.listener.finished(&[0.0; WINDOW])?;
        engine.listener.words(&vec![0.0; EAR_RATE as usize]);
        engine.speak("Hello, it's me.", &mut |_| true)?;
        Ok(engine)
    }
}

impl Voice for Engine {
    fn speak(&self, text: &str, out: &mut dyn FnMut(&[f32]) -> bool) -> Result<()> {
        let text = spoken(text);
        if text.is_empty() {
            return Ok(());
        }
        let said = |e| AppError::internal(format!("speaking: {e}"));
        let mut trim = Trim::default();
        for part in parts(&text) {
            for piece in self.speaker.stream(part).map_err(said)? {
                let piece = trim.push(&piece.map_err(said)?);
                if !piece.is_empty() && !out(&piece) {
                    return Ok(());
                }
            }
        }
        out(&trim.end());
        Ok(())
    }

    fn ear(&self) -> Box<dyn Ear> {
        Box::new(CallEar::new(self.listener.clone()))
    }
}

/// Phonon, in the voice whose id is `voice`. A compressor evens out its lines, whose loudest points differ by over 7 dB, and
/// a limiter keeps the raised sound from clipping.
fn speaker(dir: &Path, voice: &str) -> Result<Synth> {
    // Left alone it takes every thread there is, which is slower than a few. They are started once and sleep between lines.
    xn::threadpool::start_pool_with(PoolConfig { workers: threads() - 1, spin_budget: None }, |work| {
        std::thread::spawn(move || {
            priority::raise();
            work();
        });
    });
    let even = [
        ModuleConfig::Compressor(CompressorConfig { threshold_db: -18.0, ratio: 3.0, attack_ms: 5.0, decay_ms: 120.0, lookahead_ms: 5.0, detector: Default::default() }),
        ModuleConfig::Gain(GainConfig { gain_db: 10.0 }),
        ModuleConfig::Limiter(LimiterConfig { lookahead_ms: 2.0, headroom_db: 1.0, release_ms: 50.0 }),
    ];
    let config = read_config(dir.join(SPEECH_CONFIG)).map_err(failed)?;
    SynthBuilder::new(config, dir.join(SPEECH), Lang::En)
        .tokenizer_file(dir.join(SPEECH_TOKENS))
        .add_voice("default", dir.join(employee_voice(Some(voice)).file))
        .quant(Quant::Q80)
        .device(DeviceKind::Cpu)
        .post_process(even)
        .build()
        .map_err(failed)
}

/// ONNX Runtime, started once for the process's whole life, since it allows no second start.
fn runtime() -> Result<&'static Environment> {
    static STARTED: OnceLock<std::result::Result<Environment, String>> = OnceLock::new();
    let started = STARTED.get_or_init(|| {
        // SAFETY: sherpa-onnx links ONNX Runtime into the program, so its entry point is always there. It gives an older
        // version's functions by that version's number, or null when it has none, and `ort` copies the table.
        let api = unsafe { ((*ort::sys::OrtGetApiBase()).GetApi)(ort::sys::ORT_API_VERSION).as_ref().map(|api| std::ptr::read(api)) };
        ort::set_api(api.ok_or("this ONNX Runtime is too old")?);
        ort::init().with_telemetry(false).build().map_err(|e| e.to_string())
    });
    started.as_ref().map_err(failed)
}

/// What Silero remembers of one call from window to window.
struct Hearing {
    memory: Vec<f32>,
    /// The end of the last window.
    before: [f32; Self::BEFORE],
}

impl Hearing {
    const BEFORE: usize = 64;
}

impl Default for Hearing {
    fn default() -> Self {
        Self { memory: vec![0.0; 2 * 128], before: [0.0; Self::BEFORE] }
    }
}

impl Listener {
    fn load(dir: &Path) -> Result<Self> {
        let runtime = runtime()?;
        let path = |name| Some(dir.join(name).to_string_lossy().into_owned());
        let mut config = OfflineRecognizerConfig::default();
        config.model_config.transducer = OfflineTransducerModelConfig { encoder: path(ENCODER), decoder: path(DECODER), joiner: path(JOINER) };
        config.model_config.tokens = path(WORD_LIST);
        config.model_config.model_type = Some("nemo_transducer".into());
        config.model_config.num_threads = threads() as i32;
        Ok(Self {
            words: OfflineRecognizer::create(&config).ok_or_else(|| failed("Parakeet could not be read"))?,
            turn_end: Mutex::new(session(runtime, &dir.join(TURN_END), threads().min(2))?),
            voices: Mutex::new(session(runtime, &dir.join(VOICES), 1)?),
            spectrum: Spectrum::new(),
        })
    }

    /// How likely one window holds a voice, from 0 to 1.
    fn voice(&self, hearing: &mut Hearing, window: &[f32]) -> Result<f32> {
        let sound = [&hearing.before[..], window].concat();
        let rate = [i64::from(EAR_RATE)];
        let mut session = self.voices.lock().unwrap_or_else(PoisonError::into_inner);
        let mut run = || -> ort::Result<(f32, Vec<f32>)> {
            let found = session.run(ort::inputs![
                "input" => TensorRef::from_array_view(([1, sound.len()], &sound[..]))?,
                "state" => TensorRef::from_array_view(([2usize, 1, 128], &hearing.memory[..]))?,
                "sr" => TensorRef::from_array_view(([1usize], &rate[..]))?,
            ])?;
            Ok((found["output"].try_extract_tensor::<f32>()?.1[0], found["stateN"].try_extract_tensor::<f32>()?.1.to_vec()))
        };
        let (voice, memory) = run().map_err(failed)?;
        hearing.memory = memory;
        hearing.before.copy_from_slice(&window[window.len() - Hearing::BEFORE..]);
        Ok(voice)
    }

    /// How likely a turn that ends like `tail` is finished, from 0 to 1.
    fn finished(&self, tail: &[f32]) -> Result<f32> {
        let picture = self.spectrum.of(tail);
        let mut session = self.turn_end.lock().unwrap_or_else(PoisonError::into_inner);
        let mut run = || -> ort::Result<f32> {
            let found = session.run(ort::inputs![TensorRef::from_array_view(([1, BANDS, FRAMES], &picture[..]))?])?;
            Ok(found[0].try_extract_tensor::<f32>()?.1[0])
        };
        run().map_err(failed)
    }

    fn words(&self, clip: &[f32]) -> String {
        let stream = self.words.create_stream();
        stream.accept_waveform(EAR_RATE as i32, clip);
        self.words.decode(&stream);
        stream.get_result().map(|found| found.text).unwrap_or_default()
    }
}

/// The threads one model works with: half of the processor's, and four at most, since more are no faster.
fn threads() -> usize {
    std::thread::available_parallelism().map_or(1, |n| (n.get() / 2).clamp(1, 4))
}

/// A model on ONNX Runtime, with `threads` of its own that sleep between runs.
fn session(runtime: &Environment, path: &Path, threads: usize) -> Result<Session> {
    let mut builder = Session::builder(runtime).map_err(failed)?.with_intra_threads(threads).map_err(failed)?.with_intra_op_spinning(false).map_err(failed)?;
    builder.commit_from_file(path).map_err(failed)
}

/// Silero is this sure before a voice starts, and stays over the lower one while it goes on.
const VOICE_STARTS: f32 = 0.5;
const VOICE_GOES_ON: f32 = 0.35;
/// The loudness, as a root mean square, under which a voice is not theirs: what is left of the employee's own voice once
/// the phone has taken its echo away.
const FAINT: f32 = 0.002;

/// One call's ear: it looks for a voice as sound comes in, and a thread of its own finds the words.
struct CallEar {
    listener: Arc<Listener>,
    hearing: Hearing,
    voice: bool,
    /// Sound that does not fill a window yet.
    rest: Vec<f32>,
    turn: Turn,
    /// The job that still matters, so the thread skips those they talked over.
    wanted: Arc<AtomicU64>,
    jobs: mpsc::Sender<Job>,
    answers: mpsc::Receiver<Answer>,
}

impl CallEar {
    fn new(listener: Arc<Listener>) -> Self {
        let (jobs, asked) = mpsc::channel::<Job>();
        let (found, answers) = mpsc::channel();
        let wanted = Arc::new(AtomicU64::new(0));
        let (models, still) = (listener.clone(), wanted.clone());
        // It ends when the ear is dropped, since the jobs end then.
        std::thread::spawn(move || {
            priority::raise();
            for job in asked {
                if job.tail.is_some() && still.load(Ordering::Relaxed) != job.id {
                    continue;
                }
                let started = Instant::now();
                let (words, finished) = std::thread::scope(|s| {
                    // A turn whose end cannot be judged waits for a longer quiet.
                    let finished = s.spawn(|| {
                        priority::raise();
                        job.tail.as_deref().and_then(|tail| models.finished(tail).ok()).unwrap_or(0.0)
                    });
                    (models.words(&job.clip), finished.join().unwrap_or(0.0))
                });
                log!("call: {:.1} s of speech became words in {} ms", job.clip.len() as f32 / EAR_RATE as f32, started.elapsed().as_millis());
                if found.send(Answer { id: job.id, words, finished }).is_err() {
                    return;
                }
            }
        });
        Self { listener, hearing: Hearing::default(), voice: false, rest: Vec::new(), turn: Turn::default(), wanted, jobs, answers }
    }

    fn window(&mut self, window: &[f32], heard: &mut Vec<Heard>) {
        let loudness = (window.iter().map(|v| v * v).sum::<f32>() / window.len() as f32).sqrt();
        let sure = self.listener.voice(&mut self.hearing, window).unwrap_or(0.0);
        self.voice = loudness > FAINT && sure > if self.voice { VOICE_GOES_ON } else { VOICE_STARTS };
        let (noticed, job) = self.turn.window(window, self.voice);
        heard.extend(noticed);
        if let Some(job) = job {
            if job.tail.is_some() {
                self.wanted.store(job.id, Ordering::Relaxed);
            }
            let _ = self.jobs.send(job);
        } else if !self.turn.is_asking(self.wanted.load(Ordering::Relaxed)) {
            self.wanted.store(0, Ordering::Relaxed);
        }
        while let Ok(answer) = self.answers.try_recv() {
            heard.extend(self.turn.answered(answer));
        }
    }
}

impl Ear for CallEar {
    fn hear(&mut self, pcm: &[f32]) -> Vec<Heard> {
        let mut heard = Vec::new();
        let mut sound = std::mem::take(&mut self.rest);
        sound.extend_from_slice(pcm);
        let (windows, rest) = sound.as_chunks::<WINDOW>();
        for window in windows {
            self.window(window, &mut heard);
        }
        self.rest = rest.to_vec();
        heard
    }
}
