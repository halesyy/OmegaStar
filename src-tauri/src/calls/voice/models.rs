//! The models a call needs: which files they are, fetching them once, and loading them. Each comes from its own maker.

use super::{process, ModelState, Voice};
use crate::error::{AppError, Result};
use crate::log::log;
use crate::model::employee_voices;
use bzip2::read::BzDecoder;
use ring::digest::{Context, SHA256};
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{watch, OwnedMutexGuard};

/// One file to fetch: its name here, where it comes from at a fixed version, and what it must be.
struct Source {
    name: &'static str,
    url: String,
    size: u64,
    sha256: &'static str,
    /// For an archive, the files to take out of it. It goes once they are.
    holds: &'static [Held],
}

/// A file in an archive: its name in there and here, and what it must be.
struct Held {
    from: &'static str,
    name: &'static str,
    size: u64,
    sha256: &'static str,
}

/// Parakeet, which turns speech into words: its smallest, English only, since a call cannot wait for a larger one. NVIDIA
/// makes it, and sherpa-onnx, which runs it, publishes it in this form. CC-BY-4.0.
const PARAKEET: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models";
/// Phonon, which speaks. Apache-2.0.
const PHONON: &str = "https://huggingface.co/gradium/phonon-31m-en/resolve/a924866d9e6e2ad91fc3c797d3ef28587f021026";
/// The voices Phonon speaks in, a file each. Apache-2.0.
const PHONON_VOICES: &str = "https://huggingface.co/gradium/phonon-voices/resolve/6eb682034a8b7ddf8b0cc14664975b93f1bcb403/voices";
/// Smart Turn, which tells a finished sentence from a pause. BSD-2-Clause.
const SMART_TURN: &str = "https://huggingface.co/pipecat-ai/smart-turn-v3/resolve/f766f81d3cfdf7737ac64aad813d91bbfd56bf93";
/// Silero, which tells a voice from other sounds. MIT.
const SILERO: &str = "https://huggingface.co/onnx-community/silero-vad/resolve/e71cae966052b992a7eca6b17738916ce0eca4ec";

pub(super) const ENCODER: &str = "parakeet-encoder.onnx";
pub(super) const DECODER: &str = "parakeet-decoder.onnx";
pub(super) const JOINER: &str = "parakeet-joiner.onnx";
pub(super) const WORD_LIST: &str = "parakeet-tokens.txt";
pub(super) const SPEECH: &str = "phonon.gguf";
pub(super) const SPEECH_CONFIG: &str = "phonon-config.json";
pub(super) const SPEECH_TOKENS: &str = "phonon-tokenizer.json";
pub(super) const TURN_END: &str = "smart-turn.onnx";
pub(super) const VOICES: &str = "silero-vad.onnx";

/// The size of any one voice's file.
const VOICE_SIZE: u64 = 256_136;

/// Every file, the largest first so a full disk shows early, and the voices last.
#[rustfmt::skip]
fn sources() -> Vec<Source> {
    let file = |name, from: &str, path: &str, size, sha256| Source { name, url: format!("{from}/{path}"), size, sha256, holds: &[] };
    let mut sources = vec![
        Source { holds: PARAKEET_FILES, ..file("parakeet.tar.bz2", PARAKEET, "sherpa-onnx-nemo-parakeet_tdt_transducer_110m-en-36000-int8.tar.bz2", 108_035_095, "f628312e9fdf8686374cb01a69425c41732529d540860311f16f37cbc32cfe9b") },
        file(SPEECH, PHONON, "model.q8.gguf", 64_512_352, "a7d9aad2cd6dc66473f24a08bc6d2939030ef4d751ef82349361fbef3272dbae"),
        file(TURN_END, SMART_TURN, "smart-turn-v3.2-cpu.onnx", 8_679_182, "2bb026316b14a660486a75b1733cd3fbab8c2fd0314dc9af7be49f8cca967e4f"),
        file(VOICES, SILERO, "onnx/model.onnx", 2_243_022, "a4a068cd6cf1ea8355b84327595838ca748ec29a25bc91fc82e6c299ccdc5808"),
        file(SPEECH_TOKENS, PHONON, "tokenizer.json", 277_967, "691a00068fa7b989f2f3e5ae5daa2d1a5bb319f2d5360deafcfb19a8bb6e7936"),
        file(SPEECH_CONFIG, PHONON, "config.json", 4_634, "b5d0f88353638370d94035b7d73d7d6577c0554d78f8d7ecfd40490aae39ae85"),
    ];
    sources.extend(employee_voices().iter().map(|v| file(v.file, PHONON_VOICES, v.file, VOICE_SIZE, v.sha256)));
    sources
}

/// What is taken out of Parakeet's archive.
const PARAKEET_FILES: &[Held] = &[
    Held { from: "encoder.int8.onnx", name: ENCODER, size: 131_113_202, sha256: "0f35509ddeb9b39002fb077d979a9fe74f06eb0bc4dd5c34f512f82e5111d657" },
    Held { from: "decoder.int8.onnx", name: DECODER, size: 3_955_863, sha256: "f7c331c5504c2e593c76ed22b728e3f554af6c4a383dde862e719ced08b1da19" },
    Held { from: "joiner.int8.onnx", name: JOINER, size: 1_411_403, sha256: "bf7dff69e9f2cdbe9943d70da358f38b361c115ba0105bae7e908e0d6ec782f6" },
    Held { from: "tokens.txt", name: WORD_LIST, size: 9_953, sha256: "450e56bd2f036fe5b6aa821865838cc5aa9d8b0106134ce9a9ba0664abe6cd10" },
];

const NO_SPACE: &str = "Not enough space on this computer.";
const DROPPED: &str = "The download stopped. Check your internet and try again.";
const DAMAGED: &str = "The download came through damaged. Try again later.";
const NOT_HERE: &str = "The voice for calls is not on this computer yet.";

/// How often a download that brings nothing new is tried again before it gives up.
const TRIES: u32 = 5;
/// The wait before the first of those tries. Each one after waits twice as long.
const WAIT: Duration = Duration::from_secs(1);
/// A download that brings nothing for this long has stopped.
const STALLED: Duration = Duration::from_secs(30);
/// How many new bytes it takes to tell anyone watching.
const STEP: u64 = 1024 * 1024;

/// The voice models on this computer. Cheap to clone.
#[derive(Clone)]
pub struct Models(Arc<Inner>);

struct Inner {
    dir: PathBuf,
    sources: Vec<Source>,
    wait: Duration,
    state: watch::Sender<ModelState>,
    /// Changes when the fetch under way is to stop.
    off: watch::Sender<()>,
    /// Held by the fetch that writes the files, so one that starts right after a stop waits for the last to let go.
    files: Arc<tokio::sync::Mutex<()>>,
}

/// One fetch, from `Models::fetch` until all is here or `Models::stop`.
struct Job {
    inner: Arc<Inner>,
    /// How many bytes there are to fetch.
    total: u64,
    client: reqwest::Client,
    off: watch::Receiver<()>,
    files: Arc<OwnedMutexGuard<()>>,
}

/// A file being read for a `Job`. It cannot be read any further once that has stopped.
struct Reading {
    file: File,
    off: watch::Receiver<()>,
    _files: Arc<OwnedMutexGuard<()>>,
}

/// Why one try at a file ended early.
enum Stop {
    /// The connection failed or fell silent; whether it brought anything first.
    Dropped { progress: bool },
    /// The whole file came, and it is not the right one.
    Damaged,
    /// Trying again cannot help: the sentence to show.
    ForGood(String),
}

impl From<io::Error> for Stop {
    fn from(e: io::Error) -> Self {
        match e.kind() {
            ErrorKind::StorageFull | ErrorKind::QuotaExceeded => Stop::ForGood(NO_SPACE.into()),
            _ => Stop::ForGood(format!("The download could not be saved: {e}")),
        }
    }
}

impl Models {
    /// The models kept in `dir`, which is made when first needed.
    pub fn new(dir: PathBuf) -> Self {
        Self::of(dir, sources(), WAIT)
    }

    fn of(dir: PathBuf, sources: Vec<Source>, wait: Duration) -> Self {
        let inner = Inner { dir, sources, wait, state: watch::Sender::new(ModelState::Ready), off: watch::Sender::new(()), files: Default::default() };
        inner.state.send_replace(inner.on_disk());
        Self(Arc::new(inner))
    }

    /// Where the models stand now.
    pub fn state(&self) -> ModelState {
        let known = self.0.state.borrow().clone();
        if !matches!(known, ModelState::Missing { .. } | ModelState::Ready) {
            return known;
        }
        let seen = self.0.on_disk();
        self.0.state.send_if_modified(|s| *s == known && known != seen && { *s = seen.clone(); true });
        seen
    }

    pub fn subscribe(&self) -> watch::Receiver<ModelState> {
        self.0.state.subscribe()
    }

    /// Fetches what is missing, carrying on where an earlier try stopped. Does nothing while a fetch runs or once
    /// all is here.
    pub fn fetch(&self) {
        let mut off = self.0.off.subscribe();
        let seen = self.0.on_disk();
        let ModelState::Missing { total } = seen else {
            self.0.state.send_if_modified(|s| !matches!(s, ModelState::Fetching { .. } | ModelState::Ready) && { *s = seen; true });
            return;
        };
        let begins = ModelState::Fetching { done: 0, total };
        if !self.0.state.send_if_modified(|s| !is_off(&off) && !matches!(s, ModelState::Fetching { .. }) && { *s = begins; true }) {
            return;
        }
        let inner = self.0.clone();
        tauri::async_runtime::spawn(async move {
            let files = Arc::new(inner.files.clone().lock_owned().await);
            let job = Job { inner, total, client: crate::proxy::client(), off: off.clone(), files };
            let end = tokio::select! {
                end = job.fetch_all() => end,
                _ = off.changed() => return,
            };
            job.tell(match end {
                Ok(()) => ModelState::Ready,
                Err(message) => {
                    log!("the voice models did not all arrive: {message}");
                    ModelState::Failed { message }
                }
            });
        });
    }

    /// Stops a fetch under way. What it brought stays, for the next one to carry on from.
    pub fn stop(&self) {
        self.0.off.send_replace(());
        let seen = self.0.on_disk();
        self.0.state.send_if_modified(|s| *s != seen && { *s = seen; true });
    }

    /// The voice whose id is `voice`, loaded and warmed up. It leaves memory when the last holder lets go.
    pub async fn load(&self, voice: &str) -> Result<Arc<dyn Voice>> {
        if self.0.on_disk() != ModelState::Ready {
            return Err(AppError::conflict(NOT_HERE));
        }
        process::start(&self.0.dir, voice).await
    }
}

impl Source {
    /// Whether what it brings is in `dir`. A file takes its own name only once its contents are checked, so its size is
    /// enough.
    fn is_in(&self, dir: &Path) -> bool {
        let here = |name, size| size_of(&dir.join(name)) == Some(size);
        if self.holds.is_empty() { here(self.name, self.size) } else { self.holds.iter().all(|h| here(h.name, h.size)) }
    }
}

impl Inner {
    fn missing(&self) -> impl Iterator<Item = &Source> {
        self.sources.iter().filter(|s| !s.is_in(&self.dir))
    }

    /// Where the models stand by the files alone.
    fn on_disk(&self) -> ModelState {
        match self.missing().map(|s| s.size).sum() {
            0 => ModelState::Ready,
            total => ModelState::Missing { total },
        }
    }

    /// Where a file is kept while it is still arriving.
    fn part(&self, source: &Source) -> PathBuf {
        self.dir.join(format!("{}.part", source.name))
    }
}

impl Job {
    /// Tells anyone watching where the models stand, unless this has stopped.
    fn tell(&self, state: ModelState) {
        self.inner.state.send_if_modified(|s| !is_off(&self.off) && { *s = state; true });
    }

    /// The error is a sentence to show.
    async fn fetch_all(&self) -> std::result::Result<(), String> {
        let inner = &self.inner;
        fs::create_dir_all(&inner.dir).map_err(|e| format!("The download could not be saved: {e}"))?;
        let here: u64 = inner.missing().filter_map(|s| size_of(&inner.part(s))).sum();
        let unpacked: u64 = inner.missing().flat_map(|s| s.holds).map(|h| h.size).sum();
        if too_big(self.total.saturating_sub(here) + unpacked, crate::office::free_bytes(&inner.dir)) {
            return Err(NO_SPACE.into());
        }
        let mut before = 0;
        for source in inner.missing() {
            self.fetch_one(source, before).await?;
            before += source.size;
        }
        Ok(())
    }

    /// Fetches one file, trying again after a dropped connection.
    async fn fetch_one(&self, source: &Source, before: u64) -> std::result::Result<(), String> {
        let (mut idle, mut damaged) = (0, false);
        loop {
            match self.pull(source, before).await {
                Ok(()) => return Ok(()),
                Err(Stop::ForGood(message)) => return Err(message),
                Err(Stop::Damaged) if damaged => return Err(DAMAGED.into()),
                Err(Stop::Damaged) => damaged = true,
                Err(Stop::Dropped { progress }) => {
                    idle = if progress { 1 } else { idle + 1 };
                    if idle > TRIES {
                        return Err(DROPPED.into());
                    }
                    tokio::time::sleep(self.inner.wait * 2u32.pow(idle - 1)).await;
                }
            }
        }
    }

    /// One try at a file: the rest of it into its part file, then its size and contents checked, then its own name, or
    /// for an archive its files.
    async fn pull(&self, source: &Source, before: u64) -> std::result::Result<(), Stop> {
        let part = self.inner.part(source);
        let mut have = size_of(&part).unwrap_or(0);
        if have < source.size {
            have = self.download(source, &part, have, before).await?;
        }
        let whole = have == source.size && self.read(&part, |mut file| copy(&mut file, &mut io::sink())).await? == source.sha256;
        let kept = match source.holds {
            _ if !whole => Err(Stop::Damaged),
            [] => return Ok(fs::rename(&part, self.inner.dir.join(source.name))?),
            holds => {
                let dir = self.inner.dir.clone();
                self.read(&part, move |file| unpack(file, holds, &dir)).await
            }
        };
        if matches!(kept, Ok(()) | Err(Stop::Damaged)) {
            fs::remove_file(&part)?;
        }
        kept
    }

    /// Does `work` with the file at `path`, on a thread that may take its time.
    async fn read<T: Send + 'static, E: Into<Stop> + Send + 'static>(
        &self,
        path: &Path,
        work: impl FnOnce(Reading) -> std::result::Result<T, E> + Send + 'static,
    ) -> std::result::Result<T, Stop> {
        let file = Reading { file: File::open(path)?, off: self.off.clone(), _files: self.files.clone() };
        let done = tokio::task::spawn_blocking(move || work(file)).await;
        done.map_err(|e| Stop::ForGood(format!("checking the download: {e}")))?.map_err(Into::into)
    }

    /// Adds to `part`, which holds `have` bytes, until the server has sent the rest; returns how many it holds then.
    async fn download(&self, source: &Source, part: &Path, mut have: u64, before: u64) -> std::result::Result<u64, Stop> {
        let silent = Stop::Dropped { progress: false };
        let mut request = self.client.get(&source.url);
        if have > 0 {
            request = request.header(reqwest::header::RANGE, format!("bytes={have}-"));
        }
        let Ok(Ok(mut answer)) = tokio::time::timeout(STALLED, request.send()).await else { return Err(silent) };
        let mut file = match answer.status().as_u16() {
            206 => File::options().append(true).open(part)?,
            200 => {
                have = 0;
                File::create(part)?
            }
            code => {
                log!("{} answered HTTP {code}", source.name);
                return Err(silent);
            }
        };
        let (start, mut told) = (have, None);
        while have <= source.size {
            if told.is_none_or(|t| have - t >= STEP) {
                told = Some(have);
                self.tell(ModelState::Fetching { done: before + have, total: self.total });
            }
            match tokio::time::timeout(STALLED, answer.chunk()).await {
                Ok(Ok(Some(bytes))) => {
                    file.write_all(&bytes)?;
                    have += bytes.len() as u64;
                }
                Ok(Ok(None)) => break,
                _ => return Err(Stop::Dropped { progress: have > start }),
            }
        }
        if have < source.size {
            return Err(Stop::Dropped { progress: have > start });
        }
        file.sync_all()?;
        Ok(have)
    }
}

impl Read for Reading {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if is_off(&self.off) {
            return Err(io::Error::other("stopped"));
        }
        self.file.read(buffer)
    }
}

/// Whether a fetch that watches `off` is to stop.
fn is_off(off: &watch::Receiver<()>) -> bool {
    off.has_changed().unwrap_or(true)
}

/// Takes the files `holds` names out of the archive and into `dir`, each under its own name there once it is checked.
/// Nothing else in the archive is written, whatever it says its name is.
fn unpack(archive: impl Read, holds: &[Held], dir: &Path) -> std::result::Result<(), Stop> {
    let mut left: Vec<&Held> = holds.iter().collect();
    for entry in tar::Archive::new(BzDecoder::new(archive)).entries()? {
        let entry = entry?;
        let Some(i) = left.iter().position(|h| entry.path().is_ok_and(|path| path.ends_with(h.from))) else { continue };
        let held = left.swap_remove(i);
        let part = dir.join(format!("{}.part", held.name));
        let taken = take_out(entry, held, &part).and_then(|()| Ok(fs::rename(&part, dir.join(held.name))?));
        if taken.is_err() {
            let _ = fs::remove_file(&part);
        }
        taken?;
    }
    if left.is_empty() { Ok(()) } else { Err(Stop::Damaged) }
}

/// Writes what `from` holds to `part`, and checks that it is `held`.
fn take_out(from: impl Read, held: &Held, part: &Path) -> std::result::Result<(), Stop> {
    let mut file = File::create(part)?;
    let sum = copy(&mut from.take(held.size + 1), &mut file)?;
    file.sync_all()?;
    if sum == held.sha256 { Ok(()) } else { Err(Stop::Damaged) }
}

/// `None` when there is no file at `path`.
fn size_of(path: &Path) -> Option<u64> {
    fs::metadata(path).ok().filter(|m| m.is_file()).map(|m| m.len())
}

/// Whether `need` bytes do not fit in `free`. Unknown free space never stops a download. Pure.
fn too_big(need: u64, free: Option<u64>) -> bool {
    free.is_some_and(|free| need > free)
}

/// Copies `from` to `to`, and gives the SHA-256 of what it was, in hex.
fn copy(from: &mut impl Read, to: &mut impl Write) -> io::Result<String> {
    let mut sum = Context::new(&SHA256);
    let mut buffer = vec![0; 1024 * 1024];
    loop {
        match from.read(&mut buffer)? {
            0 => break,
            n => {
                sum.update(&buffer[..n]);
                to.write_all(&buffer[..n])?;
            }
        }
    }
    Ok(sum.finish().as_ref().iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::temp_dir;
    use std::sync::Mutex;
    use tar::EntryType;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// What the test server does with one request.
    #[derive(Clone, Copy)]
    enum Reply {
        /// Sends what was asked for.
        Rest,
        /// Sends this many bytes of it, then hangs up.
        Cut(usize),
        /// Sends this many bytes of it, then nothing until the other side hangs up.
        Hold(usize),
        /// Sends the whole file, whatever part was asked for.
        Whole,
        /// Answers with an error.
        Broken,
    }

    /// A server that gives `body`, following `replies` and then repeating the last, and the first byte each request
    /// asked for.
    async fn server(body: Vec<u8>, replies: Vec<Reply>) -> (String, Arc<Mutex<Vec<usize>>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/model", listener.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(vec![]));
        let seen = asked.clone();
        tokio::spawn(async move {
            let mut replies = replies.iter().chain(std::iter::repeat(&replies[replies.len() - 1]));
            loop {
                let (mut s, _) = listener.accept().await.unwrap();
                let mut request = vec![0; 4096];
                // A fetch stopped as it connected asks for nothing.
                let Ok(n @ 1..) = s.read(&mut request).await else { continue };
                let request = String::from_utf8_lossy(&request[..n]).to_lowercase();
                let from = request.split("range: bytes=").nth(1).and_then(|r| r.split('-').next()?.parse().ok()).unwrap_or(0);
                seen.lock().unwrap().push(from);
                let reply = *replies.next().unwrap();
                let (status, rest) = match reply {
                    Reply::Broken => ("500 Internal Server Error", &[][..]),
                    Reply::Whole => ("200 OK", &body[..]),
                    _ if from == 0 => ("200 OK", &body[..]),
                    _ => ("206 Partial Content", &body[from..]),
                };
                let head = format!("HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", rest.len());
                let _ = s.write_all(head.as_bytes()).await;
                let sent = if let Reply::Cut(n) | Reply::Hold(n) = reply { &rest[..n] } else { rest };
                let _ = s.write_all(sent).await;
                if let Reply::Hold(_) = reply {
                    let _ = s.read(&mut [0]).await;
                }
                let _ = s.shutdown().await;
            }
        });
        (url, asked)
    }

    /// A model file of three megabytes.
    fn body() -> Vec<u8> {
        (0..3_000_000u32).map(|i| (i / 7) as u8).collect()
    }

    fn sum(of: &[u8]) -> &'static str {
        copy(&mut &*of, &mut io::sink()).unwrap().leak()
    }

    /// The models in `dir`: the one file at `url`, whose contents must be `body()`.
    fn one_file(dir: &Path, url: String) -> Models {
        Models::of(dir.join("voice"), vec![Source { name: "model", url, size: 3_000_000, sha256: sum(&body()), holds: &[] }], Duration::from_millis(1))
    }

    /// The models in `dir`: `one.onnx` and `two.txt`, which hold "one" and "two", from `archive` at `url`.
    fn an_archive(dir: &Path, url: String, archive: &[u8]) -> Models {
        let held = |from, name, holds: &[u8]| Held { from, name, size: 3, sha256: sum(holds) };
        let holds = vec![held("one.int8.onnx", "one.onnx", b"one"), held("two.txt", "two.txt", b"two")].leak();
        Models::of(dir.join("voice"), vec![Source { name: "all.tar.bz2", url, size: archive.len() as u64, sha256: sum(archive), holds }], Duration::from_millis(1))
    }

    /// An archive of `entries`, each a name, what it is, and what it holds or, for a link, points at.
    fn packed(entries: &[(&str, EntryType, &[u8])]) -> Vec<u8> {
        let mut archive = tar::Builder::new(bzip2::write::BzEncoder::new(vec![], bzip2::Compression::best()));
        for (name, kind, holds) in entries {
            let mut header = tar::Header::new_gnu();
            // By hand, since the crate refuses to write the names a hostile archive has.
            header.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
            header.set_entry_type(*kind);
            header.set_mode(0o644);
            let holds = if *kind == EntryType::Regular {
                *holds
            } else {
                header.as_old_mut().linkname[..holds.len()].copy_from_slice(holds);
                &[]
            };
            header.set_size(holds.len() as u64);
            header.set_cksum();
            archive.append(&header, holds).unwrap();
        }
        archive.into_inner().unwrap().finish().unwrap()
    }

    /// Every file and folder under `dir`, by its path there.
    fn all_in(dir: &Path) -> Vec<String> {
        let mut found = vec![];
        for entry in fs::read_dir(dir).unwrap().map(|e| e.unwrap()) {
            let name = entry.file_name().into_string().unwrap();
            if entry.file_type().unwrap().is_dir() {
                found.extend(all_in(&entry.path()).iter().map(|inner| format!("{name}/{inner}")));
            }
            found.push(name);
        }
        found.sort();
        found
    }

    /// Fetches and waits for the end.
    async fn fetched(models: &Models) -> ModelState {
        models.fetch();
        models.subscribe().wait_for(|s| matches!(s, ModelState::Ready | ModelState::Failed { .. })).await.unwrap().clone()
    }

    fn failed(message: &str) -> ModelState {
        ModelState::Failed { message: message.into() }
    }

    #[tokio::test]
    async fn a_cut_download_carries_on_where_it_stopped() {
        let dir = temp_dir("voice-cut");
        let (url, asked) = server(body(), vec![Reply::Cut(1_000_000), Reply::Broken, Reply::Rest]).await;
        let models = one_file(&dir, url);
        assert_eq!(models.state(), ModelState::Missing { total: 3_000_000 });
        assert_eq!(fetched(&models).await, ModelState::Ready);
        assert_eq!(fs::read(dir.join("voice/model")).unwrap(), body());
        assert!(!dir.join("voice/model.part").exists());
        let asked = asked.lock().unwrap().clone();
        assert_eq!((asked[0], asked[1], asked.len()), (0, asked[2], 3), "{asked:?}");
        assert!(asked[1] > 0, "{asked:?}");
        fs::remove_file(dir.join("voice/model")).unwrap();
        assert_eq!(models.state(), ModelState::Missing { total: 3_000_000 });
    }

    #[tokio::test]
    async fn a_part_left_by_an_earlier_start_is_used_and_never_counts_as_whole() {
        let dir = temp_dir("voice-part");
        let (url, asked) = server(body(), vec![Reply::Rest]).await;
        fs::create_dir_all(dir.join("voice")).unwrap();
        fs::write(dir.join("voice/model.part"), &body()[..2_000_000]).unwrap();
        let models = one_file(&dir, url);
        assert_eq!(models.state(), ModelState::Missing { total: 3_000_000 });
        assert_eq!(fetched(&models).await, ModelState::Ready);
        assert_eq!(*asked.lock().unwrap(), [2_000_000]);
        assert_eq!(fs::read(dir.join("voice/model")).unwrap(), body());
    }

    #[tokio::test]
    async fn a_server_that_cannot_carry_on_starts_the_file_over() {
        let dir = temp_dir("voice-over");
        let (url, _) = server(body(), vec![Reply::Cut(1_000_000), Reply::Whole]).await;
        assert_eq!(fetched(&one_file(&dir, url)).await, ModelState::Ready);
        assert_eq!(fs::read(dir.join("voice/model")).unwrap(), body());
    }

    #[tokio::test]
    async fn the_wrong_contents_are_thrown_away() {
        let dir = temp_dir("voice-wrong");
        let mut wrong = body();
        wrong[1_500_000] ^= 1;
        let (url, asked) = server(wrong, vec![Reply::Rest]).await;
        let models = one_file(&dir, url);
        assert_eq!(fetched(&models).await, failed(DAMAGED));
        assert_eq!(*asked.lock().unwrap(), [0, 0], "one more try, from the start");
        assert_eq!(fs::read_dir(dir.join("voice")).unwrap().count(), 0);
        assert!(models.load("reuben").await.is_err_and(|e| e.message == NOT_HERE));
    }

    #[tokio::test]
    async fn a_stopped_download_ends_at_once_and_the_next_carries_on() {
        let dir = temp_dir("voice-stop");
        let (url, asked) = server(body(), vec![Reply::Hold(2_000_000), Reply::Rest]).await;
        let models = one_file(&dir, url);
        let mut states = models.subscribe();
        models.fetch();
        states.wait_for(|s| matches!(s, ModelState::Fetching { done, .. } if *done > 0)).await.unwrap();
        models.stop();
        assert_eq!(models.state(), ModelState::Missing { total: 3_000_000 });
        models.fetch();
        models.stop();
        assert_eq!(fetched(&models).await, ModelState::Ready, "on again before the last one had let go");
        assert_eq!(fs::read(dir.join("voice/model")).unwrap(), body());
        let asked = asked.lock().unwrap().clone();
        assert!(asked[0] == 0 && asked[1..].iter().all(|from| *from >= STEP as usize), "{asked:?}");
        models.stop();
        assert_eq!(models.state(), ModelState::Ready, "what is here stays");
    }

    #[tokio::test]
    async fn an_archive_gives_the_files_it_is_for_and_goes() {
        let dir = temp_dir("voice-archive");
        let archive = packed(&[
            ("./model/", EntryType::Directory, b""),
            ("./model/two.txt", EntryType::Regular, b"two"),
            ("./model/test/0.wav", EntryType::Regular, b"a sound"),
            ("./model/one.int8.onnx", EntryType::Regular, b"one"),
        ]);
        let (url, _) = server(archive.clone(), vec![Reply::Cut(100), Reply::Rest]).await;
        let models = an_archive(&dir, url, &archive);
        assert_eq!(models.state(), ModelState::Missing { total: archive.len() as u64 });
        assert_eq!(fetched(&models).await, ModelState::Ready);
        assert_eq!(all_in(&dir), ["voice", "voice/one.onnx", "voice/two.txt"]);
        assert_eq!(fs::read(dir.join("voice/one.onnx")).unwrap(), b"one");
        assert_eq!(models.state(), ModelState::Ready);
    }

    #[tokio::test]
    async fn a_damaged_or_stuffed_archive_is_refused_and_writes_nothing() {
        use EntryType::{Link, Regular, Symlink};
        let good = packed(&[("one.int8.onnx", Regular, b"one"), ("two.txt", Regular, b"two")]);
        let mut damaged = good.clone();
        damaged[60] ^= 1;
        let mut refused = vec![(damaged, &good)];
        let stuffed = [
            packed(&[("one.int8.onnx", Regular, b"one")]),
            packed(&[("one.int8.onnx", Regular, b"uno"), ("two.txt", Regular, b"two")]),
            packed(&[("one.int8.onnx", Regular, &[b'1'; 100_000]), ("two.txt", Regular, b"two")]),
            packed(&[("../one.int8.onnx", Regular, b"out"), ("../../two.txt", Regular, b"two")]),
            packed(&[("one.int8.onnx", Symlink, b"../yours"), ("two.txt", Regular, b"two")]),
            packed(&[("one.int8.onnx", Link, b"../yours"), ("two.txt", Regular, b"two")]),
        ];
        refused.extend(stuffed.iter().map(|archive| (archive.clone(), archive)));
        for (i, (sent, pinned)) in refused.into_iter().enumerate() {
            let dir = temp_dir("voice-stuffed");
            fs::write(dir.join("yours"), b"one").unwrap();
            let (url, _) = server(sent, vec![Reply::Rest]).await;
            assert_eq!(fetched(&an_archive(&dir, url, pinned)).await, failed(DAMAGED), "{i}");
            let left = all_in(&dir);
            assert!(left.iter().all(|name| ["voice", "voice/two.txt", "voice/one.onnx", "yours"].contains(&name.as_str())), "{i}: {left:?}");
            if let Ok(one) = fs::read(dir.join("voice/one.onnx")) {
                assert_eq!(one, b"one", "{i}");
            }
            assert_eq!(fs::read(dir.join("yours")).unwrap(), b"one", "{i}");
        }
    }

    #[tokio::test]
    async fn a_server_that_stays_away_ends_the_fetch_and_a_new_one_can_start() {
        let dir = temp_dir("voice-away");
        let (url, asked) = server(body(), [vec![Reply::Broken; TRIES as usize + 1], vec![Reply::Rest]].concat()).await;
        let models = one_file(&dir, url);
        assert_eq!(fetched(&models).await, failed(DROPPED));
        assert_eq!(models.state(), failed(DROPPED));
        assert_eq!(asked.lock().unwrap().len(), TRIES as usize + 1);
        assert_eq!(fetched(&models).await, ModelState::Ready);
    }

    #[tokio::test]
    async fn progress_only_grows_and_a_second_fetch_joins_the_first() {
        let dir = temp_dir("voice-progress");
        let (url, asked) = server(body(), vec![Reply::Rest]).await;
        let models = one_file(&dir, url);
        let mut states = models.subscribe();
        models.fetch();
        models.fetch();
        let mut last = 0;
        loop {
            match states.borrow_and_update().clone() {
                ModelState::Fetching { done, total } => {
                    assert!(done >= last && total == 3_000_000, "{done} after {last}");
                    last = done;
                }
                ModelState::Ready => break,
                other => assert_eq!(other, ModelState::Missing { total: 3_000_000 }),
            }
            states.changed().await.unwrap();
        }
        assert_eq!(asked.lock().unwrap().len(), 1);
    }

    #[test]
    fn a_disk_too_full_for_the_rest_is_known_before_it_starts() {
        assert!(too_big(10, Some(9)));
        assert!(!too_big(10, Some(10)));
        assert!(!too_big(10, None));
    }

    /// Linux's `/dev/full` answers every write as a full disk does.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_disk_that_fills_up_says_so() {
        let dir = temp_dir("voice-full");
        let (url, _) = server(body(), vec![Reply::Rest]).await;
        fs::create_dir_all(dir.join("voice")).unwrap();
        std::os::unix::fs::symlink("/dev/full", dir.join("voice/model.part")).unwrap();
        assert_eq!(fetched(&one_file(&dir, url)).await, failed(NO_SPACE));
    }

    #[test]
    fn every_model_file_is_pinned() {
        let sources = sources();
        assert!(sources.iter().all(|s| s.sha256.len() == 64 && (s.url.contains("/resolve/") || s.url.starts_with(PARAKEET)) && s.size > 0));
        assert!(sources.iter().flat_map(|s| s.holds).all(|h| h.sha256.len() == 64 && h.size > 0));
        assert_eq!(sources.iter().map(|s| s.size).sum::<u64>(), 187_850_428);
    }
}
