//! The voice in a process of its own: OmegaStar started once more with `PROCESS_FLAG`, for one call. All the memory the models
//! take goes back when the call ends, and a library that crashes ends the call and not the app.
//!
//! The two talk in frames over that process's stdin and stdout. The app's ends of them close however the app goes, and
//! the process leaves when they do.

use super::engine::Engine;
use super::{Ear, Heard, Voice};
use crate::calls::priority;
use crate::error::{AppError, Result};
use crate::log::log;
use futures_util::future::BoxFuture;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::sync::{oneshot, watch};

/// What OmegaStar is started with to be a call's voice.
pub const PROCESS_FLAG: &str = "--call-voice";
/// Comes before the first frame from the process. Whatever a library prints as it starts is before it, and passed over.
const MARK: &[u8] = b"\0call-voice\0";
/// The longest part of a frame, in bytes. One that claims to be longer is no frame.
const LONGEST: usize = 16 * 1024 * 1024;
/// How long the models have to load.
const LOAD_WITHIN: Duration = Duration::from_secs(60);
/// How long the process has to answer, or to make more of a sentence. One that takes longer is stuck.
const ANSWER_WITHIN: Duration = Duration::from_secs(10);
/// How much the log takes of what one process prints, in bytes.
const LOGGED: u64 = 64 * 1024;

/// What the app asks for.
#[derive(Serialize, Deserialize)]
#[serde(tag = "ask", rename_all = "camelCase")]
enum Ask {
    /// Load the models in `dir`, to speak in the voice whose id is `voice`.
    Load { dir: PathBuf, voice: String },
    Speak { text: String },
    /// Speak no more of it.
    Stop,
    /// Let ear `ear` hear the sound that comes with this. A new number is a fresh ear.
    Hear { ear: u32 },
    /// Ear `ear` is not needed any more.
    Drop { ear: u32 },
}

/// What the process tells the app.
#[derive(Serialize, Deserialize)]
#[serde(tag = "told", rename_all = "camelCase")]
enum Told {
    /// The models are loaded.
    Ready,
    /// They are not, and why.
    Failed { message: String },
    /// The next sound of what is being spoken comes with this.
    Sound,
    /// There is no more of it, or it could not be spoken.
    Spoken { error: Option<String> },
    /// What the ear noticed in the sound it was last given.
    Heard { heard: Vec<Heard> },
}

/// Writes one frame: how long `message` and `sound` are in bytes, then both.
fn write(to: &mut impl Write, message: &impl Serialize, sound: &[f32]) -> io::Result<()> {
    let message = serde_json::to_vec(message)?;
    let mut frame = Vec::with_capacity(8 + message.len() + size_of_val(sound));
    frame.extend((message.len() as u32).to_le_bytes());
    frame.extend((size_of_val(sound) as u32).to_le_bytes());
    frame.extend(message);
    frame.extend(sound.iter().flat_map(|v| v.to_le_bytes()));
    to.write_all(&frame)?;
    to.flush()
}

/// The next frame's message and sound. `None` when the other side has gone, or sends what is no frame.
fn read<T: DeserializeOwned>(from: &mut impl Read) -> Option<(T, Vec<f32>)> {
    let mut part = |length: usize| {
        let mut bytes = vec![0; Some(length).filter(|n| *n <= LONGEST)?];
        from.read_exact(&mut bytes).ok()?;
        Some(bytes)
    };
    let lengths = part(8)?;
    let (lengths, _) = lengths.as_chunks::<4>();
    let message = serde_json::from_slice(&part(u32::from_le_bytes(lengths[0]) as usize)?).ok()?;
    let sound = part(u32::from_le_bytes(lengths[1]) as usize)?;
    Some((message, sound.as_chunks::<4>().0.iter().map(|v| f32::from_le_bytes(*v)).collect()))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

// ---------------------------------------------------------------------------------------------
// In the process

/// Is a call's voice for the app that started this process, for as long as that wants one.
pub fn process_main() {
    serve(|dir, voice| Ok(Arc::new(Engine::load(dir, voice)?)));
}

/// Loads a voice with `load` and does what the app asks of it. The process leaves when the app stops asking; this returns
/// only when it never did.
fn serve(load: impl FnOnce(&Path, &str) -> Result<Arc<dyn Voice>>) {
    let mut asks = io::stdin();
    let Some((Ask::Load { dir, voice }, _)) = read(&mut asks) else { return };
    let Ok(mut out) = own_stdout() else { return };
    let _ = out.write_all(MARK);
    let out = Arc::new(Mutex::new(out));
    // An app that has gone is noticed where it is read from.
    let tell = move |told: Told, sound: &[f32]| drop(write(&mut *lock(&out), &told, sound));

    let (lines, to_speak) = mpsc::channel::<String>();
    let (sounds, to_hear) = mpsc::channel::<(u32, Option<Vec<f32>>)>();
    let stop = Arc::new(AtomicBool::new(false));
    std::thread::spawn({
        let stop = stop.clone();
        move || {
            priority::raise();
            while let Some((ask, pcm)) = read(&mut asks) {
                match ask {
                    Ask::Speak { text } => {
                        stop.store(false, Ordering::SeqCst);
                        let _ = lines.send(text);
                    }
                    Ask::Stop => stop.store(true, Ordering::SeqCst),
                    Ask::Hear { ear } => drop(sounds.send((ear, Some(pcm)))),
                    Ask::Drop { ear } => drop(sounds.send((ear, None))),
                    Ask::Load { .. } => break,
                }
            }
            leave();
        }
    });

    let voice = match load(&dir, &voice) {
        Ok(voice) => voice,
        Err(e) => {
            tell(Told::Failed { message: e.message }, &[]);
            leave();
        }
    };
    std::thread::spawn({
        let (voice, tell) = (voice.clone(), tell.clone());
        move || {
            priority::raise();
            let mut ears = HashMap::new();
            for (ear, sound) in to_hear {
                match sound {
                    Some(pcm) => tell(Told::Heard { heard: ears.entry(ear).or_insert_with(|| voice.ear()).hear(&pcm) }, &[]),
                    None => drop(ears.remove(&ear)),
                }
            }
        }
    });
    priority::raise();
    tell(Told::Ready, &[]);
    for text in to_speak {
        let spoken = voice.speak(&text, &mut |pcm| {
            tell(Told::Sound, pcm);
            !stop.load(Ordering::SeqCst)
        });
        tell(Told::Spoken { error: spoken.err().map(|e| e.message) }, &[]);
    }
}

/// The way to the app that only frames take. Whatever else this process prints from now on goes to stderr, and so to the
/// app's log.
fn own_stdout() -> io::Result<File> {
    #[cfg(unix)]
    {
        use std::os::fd::AsFd;
        let out = io::stdout().as_fd().try_clone_to_owned()?;
        // SAFETY: both are this process's own, and open.
        if unsafe { libc::dup2(libc::STDERR_FILENO, libc::STDOUT_FILENO) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(out.into())
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::{AsHandle, AsRawHandle, RawHandle};
        #[link(name = "kernel32")]
        extern "system" {
            fn SetStdHandle(which: u32, handle: RawHandle) -> i32;
        }
        extern "C" {
            fn _dup2(from: i32, to: i32) -> i32;
        }
        const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
        let out = io::stdout().as_handle().try_clone_to_owned()?;
        // Rust prints to the handle, and C and C++ to their own number for it.
        // SAFETY: all of them are this process's own, and open.
        if unsafe { SetStdHandle(STD_OUTPUT_HANDLE, io::stderr().as_raw_handle()) == 0 || _dup2(2, 1) != 0 } {
            return Err(io::Error::last_os_error());
        }
        Ok(out.into())
    }
}

/// Ends this process at once. The usual way out has the libraries tidy up under threads that still use them.
fn leave() -> ! {
    #[cfg(unix)]
    // SAFETY: it only ends the process, which has nothing to save.
    unsafe {
        libc::_exit(0)
    }
    #[cfg(not(unix))]
    std::process::exit(0)
}

// ---------------------------------------------------------------------------------------------
// In the app

/// How this program is started to be a call's voice.
#[cfg(not(test))]
const ARGS: &[&str] = &[PROCESS_FLAG];
/// The tests' own program has no such flag, so it is started as the one test that serves.
#[cfg(test)]
const ARGS: &[&str] = &["calls::voice::process::tests::the_process", "--exact", "--ignored", "--nocapture"];

/// Starts the voice whose id is `voice` in a process of its own, with the models in `dir`. The process goes when the last
/// holder of the voice and its ears lets go, or when this is given up.
pub(super) async fn start(dir: &Path, voice: &str) -> Result<Arc<dyn Voice>> {
    let mut command = Command::new(std::env::current_exe()?);
    command.args(ARGS).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, crate::claude::CREATE_NO_WINDOW);
    let mut child = command.spawn()?;
    let (asks, out, errors) = (child.stdin.take().expect("piped"), child.stdout.take().expect("piped"), child.stderr.take().expect("piped"));
    let (ready, loaded) = oneshot::channel();
    let (sounds, made) = mpsc::channel();
    let (noticed, heard) = mpsc::channel();
    let (here, lost) = watch::channel(());
    let child = Arc::new(Mutex::new(Some(child)));
    let process = Arc::new(Process { child: child.clone(), asks: Mutex::new(asks), made: Mutex::new(made), heard: Mutex::new(heard), lost, ears: AtomicU32::new(0) });

    std::thread::spawn(move || {
        let mut errors = BufReader::new(errors);
        for line in (&mut errors).take(LOGGED).split(b'\n').map_while(io::Result::ok) {
            crate::log::pass_on(String::from_utf8_lossy(&line).trim_end());
        }
        // Read on, or the process would wait for room to print.
        let _ = io::copy(&mut errors, &mut io::sink());
    });
    std::thread::spawn(move || {
        priority::raise();
        let mut out = BufReader::new(out);
        let (mut ready, mut before) = (Some(ready), vec![]);
        while !before.ends_with(MARK) && out.read_until(0, &mut before).is_ok_and(|n| n > 0) {}
        while let Some((told, pcm)) = read(&mut out) {
            match told {
                Told::Ready => drop(ready.take().map(|r| r.send(Ok(())))),
                Told::Failed { message } => drop(ready.take().map(|r| r.send(Err(message)))),
                Told::Sound => drop(sounds.send(Made::Sound(pcm))),
                Told::Spoken { error } => drop(sounds.send(Made::Whole(error))),
                Told::Heard { heard } => drop(noticed.send(heard)),
            }
        }
        if let Some(ended) = end(&child) {
            log!("call: the voice's process ended by itself: {ended}");
        }
        drop(here);
    });

    process.ask(&Ask::Load { dir: dir.into(), voice: voice.into() }, &[]);
    match tokio::time::timeout(LOAD_WITHIN, loaded).await {
        Ok(Ok(Ok(()))) => Ok(Arc::new(Far(process))),
        Ok(Ok(Err(message))) => Err(AppError::internal(message)),
        Ok(Err(_)) => Err(AppError::internal("the voice's process ended as it started")),
        Err(_) => Err(AppError::internal("the voice models took too long to load")),
    }
}

/// Ends the process and waits for it to be gone, unless that was done already. Returns how it ended.
fn end(child: &Mutex<Option<Child>>) -> Option<String> {
    let mut child = lock(child).take()?;
    let _ = child.kill();
    Some(child.wait().map_or_else(|e| e.to_string(), |status| status.to_string()))
}

/// What the process made of a sentence.
enum Made {
    Sound(Vec<f32>),
    /// There is no more, or it went wrong.
    Whole(Option<String>),
}

/// The process, from the app's side.
struct Process {
    child: Arc<Mutex<Option<Child>>>,
    asks: Mutex<ChildStdin>,
    /// Held for a whole sentence, since its sound does not say which it is of.
    made: Mutex<mpsc::Receiver<Made>>,
    /// Held from the question to its answer, for the same reason.
    heard: Mutex<mpsc::Receiver<Vec<Heard>>>,
    /// Closes when the process has gone.
    lost: watch::Receiver<()>,
    /// How many ears there have been.
    ears: AtomicU32,
}

impl Process {
    /// A process that has gone is noticed where its answer is awaited.
    fn ask(&self, ask: &Ask, sound: &[f32]) {
        let _ = write(&mut *lock(&self.asks), ask, sound);
    }

    /// The next of `answers`. `None` when the process has gone, or was stuck and is ended.
    fn answer<T>(&self, answers: &mpsc::Receiver<T>) -> Option<T> {
        let answer = answers.recv_timeout(ANSWER_WITHIN);
        if matches!(answer, Err(mpsc::RecvTimeoutError::Timeout)) && end(&self.child).is_some() {
            log!("call: the voice's process stopped answering, and was ended");
        }
        answer.ok()
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        end(&self.child);
    }
}

/// The voice that lives in the process.
struct Far(Arc<Process>);

impl Voice for Far {
    fn speak(&self, text: &str, out: &mut dyn FnMut(&[f32]) -> bool) -> Result<()> {
        let made = lock(&self.0.made);
        self.0.ask(&Ask::Speak { text: text.into() }, &[]);
        let mut wanted = true;
        loop {
            match self.0.answer(&made) {
                Some(Made::Sound(pcm)) if wanted => {
                    wanted = out(&pcm);
                    if !wanted {
                        self.0.ask(&Ask::Stop, &[]);
                    }
                }
                Some(Made::Sound(_)) => {}
                Some(Made::Whole(error)) => return error.map_or(Ok(()), |message| Err(AppError::internal(message))),
                None => return Err(AppError::internal("the voice's process has gone")),
            }
        }
    }

    fn ear(&self) -> Box<dyn Ear> {
        Box::new(FarEar { ear: self.0.ears.fetch_add(1, Ordering::Relaxed), process: self.0.clone() })
    }

    fn lost(&self) -> BoxFuture<'static, ()> {
        let mut lost = self.0.lost.clone();
        Box::pin(async move { drop(lost.changed().await) })
    }
}

/// An ear that lives in the process.
struct FarEar {
    ear: u32,
    process: Arc<Process>,
}

impl Ear for FarEar {
    fn hear(&mut self, pcm: &[f32]) -> Vec<Heard> {
        let heard = lock(&self.process.heard);
        self.process.ask(&Ask::Hear { ear: self.ear }, pcm);
        self.process.answer(&heard).unwrap_or_default()
    }
}

impl Drop for FarEar {
    fn drop(&mut self) {
        self.process.ask(&Ask::Drop { ear: self.ear }, &[]);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::calls::sound::fakes::Hummer;
    use crate::calls::voice::ModelState;
    use crate::calls::Models;
    use crate::fixtures::temp_dir;
    use std::ffi::{c_char, c_int, c_void};
    use std::io::IsTerminal;

    extern "C" {
        fn puts(line: *const c_char) -> c_int;
        fn fflush(stream: *mut c_void) -> c_int;
    }

    /// Not a test of its own: the process the others start. A voice other than these is a real one.
    #[test]
    #[ignore = "the other tests start it"]
    fn the_process() {
        if io::stdin().is_terminal() {
            return;
        }
        serve(|dir, voice| {
            if ["stand-in", "broken", "slow"].contains(&voice) {
                let here = File::create(dir.join("here"))?;
                here.lock()?;
                std::mem::forget(here);
            }
            match voice {
                "stand-in" => Ok(Arc::new(StandIn(Hummer::hearing(&["Go ahead"])))),
                "broken" => Err(AppError::internal("half of it is missing")),
                "slow" => loop {
                    std::thread::park();
                },
                voice => Ok(Arc::new(Engine::load(dir, voice)?)),
            }
        });
    }

    /// Hums, and does what a few lines ask of it.
    struct StandIn(Arc<Hummer>);

    impl Voice for StandIn {
        fn speak(&self, text: &str, out: &mut dyn FnMut(&[f32]) -> bool) -> Result<()> {
            match text {
                "Print." => {
                    println!("a line of Rust's");
                    // SAFETY: a string with its end, and every stream there is.
                    unsafe {
                        puts(c"a line of C's".as_ptr());
                        fflush(std::ptr::null_mut());
                    }
                }
                "Crash." => {
                    out(&[0.5; 2400]);
                    std::process::abort();
                }
                "Hang." => loop {
                    std::thread::park();
                },
                "Complain." => (0..4 * LOGGED / 50).for_each(|_| eprintln!("a warning that a library prints over and over again")),
                "Fail." => return Err(AppError::internal("no such word")),
                _ => {}
            }
            self.0.speak(text, out)
        }

        fn ear(&self) -> Box<dyn Ear> {
            self.0.ear()
        }
    }

    /// The voices of `the_process`, which keeps a file in this folder locked for as long as it lives.
    pub(crate) struct Apart(pub PathBuf);

    impl Models for Apart {
        fn subscribe(&self) -> watch::Receiver<ModelState> {
            watch::channel(ModelState::Ready).1
        }

        fn fetch(&self) {}

        fn stop(&self) {}

        fn load(&self, voice: &str) -> BoxFuture<'static, Result<Arc<dyn Voice>>> {
            let (dir, voice) = (self.0.clone(), voice.to_string());
            Box::pin(async move { start(&dir, &voice).await })
        }
    }

    /// Whether the process of `Apart(dir)` is there.
    fn is_here(dir: &Path) -> bool {
        File::open(dir.join("here")).is_ok_and(|f| f.try_lock().is_err())
    }

    /// Waits until the process of `Apart(dir)` is there, or is not.
    pub(crate) async fn until_here(dir: &Path, here: bool) {
        let wait = async {
            while is_here(dir) != here {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(20), wait).await.expect(if here { "it starts" } else { "it goes" });
    }

    /// What `voice` says for `text`, and how it ended.
    fn said(voice: &dyn Voice, text: &str) -> (usize, Option<String>) {
        let mut samples = 0;
        let end = voice.speak(text, &mut |pcm| {
            samples += pcm.len();
            true
        });
        (samples, end.err().map(|e| e.message))
    }

    #[tokio::test]
    async fn a_voice_in_its_own_process_speaks_stops_hears_and_goes() {
        let dir = temp_dir("voice-process");
        let voice = start(&dir, "stand-in").await.unwrap();
        assert!(is_here(&dir));
        assert_eq!(said(&*voice, "Hello, Zoë"), (12_000, None), "ten characters of 50 ms");
        assert_eq!(said(&*voice, "Print."), (7_200, None), "what a library prints is no sound");
        assert_eq!(said(&*voice, "Complain."), (10_800, None), "nor is a flood of it waited for");
        assert_eq!(said(&*voice, "Fail."), (0, Some("no such word".into())));

        let mut pieces = 0;
        let stopped = voice.speak(&"Never heard. ".repeat(500), &mut |_| {
            pieces += 1;
            pieces < 3
        });
        assert!(stopped.is_ok() && pieces == 3);
        assert_eq!(said(&*voice, "Me"), (2_400, None), "nothing is left of the line that was stopped");

        let mut ear = voice.ear();
        let (hum, still) = (crate::calls::sound::fakes::hum(16_000, 600), vec![0.0; 16_000]);
        assert_eq!((ear.hear(&hum), ear.hear(&still)), (vec![Heard::Speaking], vec![Heard::Paused("Go ahead".into()), Heard::Said("Go ahead".into())]));
        assert_eq!(voice.ear().hear(&hum), [Heard::Speaking], "a second ear is fresh");

        drop(voice);
        assert!(is_here(&dir), "its ear still needs it");
        drop(ear);
        assert!(!is_here(&dir), "gone with the last of them");
    }

    #[tokio::test]
    async fn a_voice_that_does_not_load_says_why_and_leaves_no_process() {
        let dir = temp_dir("voice-process-broken");
        assert_eq!(start(&dir, "broken").await.err().unwrap().message, "half of it is missing");
        assert!(!is_here(&dir));

        let given_up = tokio::time::timeout(Duration::from_millis(1), start(&dir, "slow"));
        assert!(given_up.await.is_err());
        until_here(&dir, false).await;
    }

    #[tokio::test]
    async fn a_voice_whose_process_crashes_says_so_and_waits_for_nothing() {
        let dir = temp_dir("voice-process-crash");
        let voice = start(&dir, "stand-in").await.unwrap();
        let (mut ear, lost) = (voice.ear(), voice.lost());
        assert_eq!(said(&*voice, "Crash."), (2_400, Some("the voice's process has gone".into())));
        lost.await;
        assert_eq!(said(&*voice, "Hello."), (0, Some("the voice's process has gone".into())));
        assert_eq!(ear.hear(&[0.0; 960]), []);
        assert!(!is_here(&dir));
    }

    #[tokio::test]
    async fn a_voice_whose_process_is_stuck_is_ended() {
        let dir = temp_dir("voice-process-stuck");
        let voice = start(&dir, "stand-in").await.unwrap();
        let lost = voice.lost();
        assert_eq!(said(&*voice, "Hang."), (0, Some("the voice's process has gone".into())));
        lost.await;
        assert!(!is_here(&dir));
    }

    #[tokio::test]
    async fn the_process_leaves_when_the_app_does() {
        for voice in ["stand-in", "slow"] {
            let dir = temp_dir("voice-process-alone");
            let mut child = Command::new(std::env::current_exe().unwrap()).args(ARGS).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
            let mut asks = child.stdin.take().unwrap();
            write(&mut asks, &Ask::Load { dir: dir.to_path_buf(), voice: voice.into() }, &[]).unwrap();
            until_here(&dir, true).await;
            // The system does this for an app that is killed.
            drop(asks);
            until_here(&dir, false).await;
            child.wait().unwrap();
        }
    }
}
