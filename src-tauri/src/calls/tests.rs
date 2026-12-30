//! Calls through a relay to a test phone, with a voice that hums and an ear that is told what it hears.

use super::room::{Ending, FromPhone, Sound};
use super::sound::fakes::{hum, Mouth};
pub(crate) use super::sound::fakes::Hummer;
use super::talk::Answer;
use super::voice::apart::{until_here, Apart};
use super::voice::{EAR_RATE, VOICE_RATE};
use super::*;
use crate::model::{AppSettings, QuietHours};
use crate::remote::tests::{fake_relay_and_pushes, linked, linked_through, Phone};
use futures_util::SinkExt;
use serde_json::{json, Value};
use std::time::Duration;
use tokio::sync::Barrier;
use tokio_tungstenite::tungstenite::Message;

/// A voice already on this computer.
pub(crate) struct Loaded(pub Arc<Hummer>);

impl Models for Loaded {
    fn subscribe(&self) -> watch::Receiver<ModelState> {
        watch::channel(ModelState::Ready).1
    }

    fn fetch(&self) {}

    fn stop(&self) {}

    fn load(&self, voice: &str) -> BoxFuture<'static, Result<Arc<dyn Voice>>> {
        *self.0.loaded_as.lock().unwrap() = voice.into();
        let voice = self.0.clone();
        Box::pin(async move { Ok(voice as Arc<dyn Voice>) })
    }
}

/// What the test phone got from the computer.
#[derive(Debug)]
pub(crate) enum Got {
    Message(Value),
    /// A frame of sound, counted in `heard_ms`.
    Sound,
}

/// The linked phone's side of a call.
pub(crate) struct Handset {
    phone: Phone,
    mouth: Mouth,
    ear: opus::Decoder,
    /// The call that rings or is on.
    pub call: String,
    /// The milliseconds of sound heard, silence left out.
    pub heard_ms: usize,
}

impl Handset {
    /// Joins the call room of the pairing kept in `dir`, once the computer is in it.
    pub async fn join(dir: &Path) -> Handset {
        let pairing = store::load(dir).unwrap();
        let (room, key) = room::room_and_key(&wire::decode32(&pairing.key).unwrap());
        Handset {
            phone: Phone::join(&pairing.relay, &room, &key).await,
            mouth: Mouth::new(),
            ear: opus::Decoder::new(VOICE_RATE, opus::Channels::Mono).unwrap(),
            call: String::new(),
            heard_ms: 0,
        }
    }

    async fn seal(&mut self, plaintext: &[u8]) {
        let frame = self.phone.keys.seal(plaintext);
        self.phone.tx.send(Message::Binary(frame.into())).await.unwrap();
    }

    pub async fn send(&mut self, message: FromPhone) {
        self.seal(serde_json::to_string(&message).unwrap().as_bytes()).await;
    }

    /// The next thing the computer sends, its sound heard.
    pub async fn got(&mut self) -> Got {
        loop {
            let Message::Binary(frame) = crate::remote::tests::next(&mut self.phone.rx).await else { continue };
            let plain = self.phone.keys.open(&frame).expect("the frame opens");
            if plain[0] != 1 {
                return Got::Message(serde_json::from_slice(&plain).unwrap());
            }
            let sound = Sound::parse(&plain[1..]).expect("a frame of sound");
            for packet in &sound.packets {
                let mut pcm = [0f32; VOICE_RATE as usize / 50];
                assert_eq!(self.ear.decode_float(packet, &mut pcm, false).unwrap(), pcm.len(), "20 ms");
                if pcm.iter().any(|s| s.abs() > 0.05) {
                    self.heard_ms += 20;
                }
            }
            return Got::Sound;
        }
    }

    /// Listens until message `t` comes, and returns it.
    pub async fn until(&mut self, t: &str) -> Value {
        loop {
            if let Got::Message(message) = self.got().await {
                if message["t"] == t {
                    return message;
                }
                assert_ne!(message["t"], "end", "the call ended while waiting for {t}: {message}");
            }
        }
    }

    /// Listens until the employee has nothing more to say.
    pub async fn until_quiet(&mut self) {
        while self.until("now").await["is"] == "speaking" {}
    }

    /// Listens to `ms` more of sound. The last 420 ms of it can still be on its way to your ear.
    async fn listen(&mut self, ms: usize) {
        let enough = self.heard_ms + ms;
        while self.heard_ms < enough {
            self.got().await;
        }
    }

    /// Listens until the call ends, and returns why.
    pub async fn until_end(&mut self) -> Ending {
        loop {
            if let Got::Message(message) = self.got().await {
                if message["t"] == "end" {
                    return serde_json::from_value(message["why"].clone()).unwrap();
                }
            }
        }
    }

    /// Lets it ring, and returns the ring.
    pub async fn rings(&mut self) -> Value {
        let ring = self.until("ring").await;
        self.call = ring["call"].as_str().unwrap().into();
        self.send(FromPhone::Ringing { call: self.call.clone() }).await;
        ring
    }

    /// Answers it, with its sound running at once.
    pub async fn pick_up(&mut self, locked: bool) {
        self.send(FromPhone::Answer { call: self.call.clone(), locked }).await;
        self.send(FromPhone::Ready { call: self.call.clone() }).await;
    }

    /// Speaks for 900 ms, then keeps still for as long.
    pub async fn say(&mut self) {
        self.say_and_pause(900).await;
    }

    /// Speaks for 900 ms, then keeps still for `ms`, which is a whole number of 60 ms.
    async fn say_and_pause(&mut self, ms: usize) {
        let frames = self.mouth.frames(&[hum(EAR_RATE, 900), vec![0.0; EAR_RATE as usize * ms / 1000]].concat());
        for frame in frames {
            self.seal(&frame.to_bytes()).await;
        }
    }
}

/// The employee who calls.
fn ada() -> Who {
    Who { id: "ada".into(), name: "Ada".into(), title: "Shop manager".into() }
}

/// Settings with calls on at any hour.
pub(crate) fn on() -> CallSettings {
    CallSettings { on: true, quiet: None }
}

/// The next thing the call has for the run, within 10 seconds.
async fn action(live: &mut Live) -> Action {
    tokio::time::timeout(Duration::from_secs(10), live.actions.recv()).await.expect("the call does something").expect("the call is on")
}

/// Writes `message` as an employee does: piece by piece, then whole, and their turn is over.
fn write(live: &Live, message: &str) {
    for piece in message.split_inclusive(' ') {
        live.events.send(Event::Delta(piece.into())).unwrap();
    }
    live.events.send(Event::Text(message.into())).unwrap();
    live.events.send(Event::TurnOver).unwrap();
}

#[test]
fn a_call_rings_only_when_it_may() {
    let night = QuietHours { start_minute: 21 * 60, end_minute: 7 * 60 };
    let calls = CallSettings { on: true, quiet: Some(night) };
    let (noon, late) = (12 * 60, 21 * 60 + 30);
    let none = Status::default();
    let silent = Status { paired_at: Some(chrono::Utc::now()), ..none.clone() };
    let phone = Status { can_ring: true, ..silent.clone() };
    assert_eq!(refusal(&CallSettings::default(), &none, false, false, late), Some(Why::Off), "off until you turn it on");
    assert_eq!(refusal(&calls, &none, false, false, late), Some(Why::NoPhone));
    assert_eq!(refusal(&calls, &silent, false, false, late), Some(Why::NotReady));
    assert_eq!(refusal(&calls, &silent, true, false, late), Some(Why::Quiet));
    assert_eq!(refusal(&calls, &silent, true, false, noon), Some(Why::CantRing), "a phone that has not said where to ring it");
    assert_eq!(refusal(&calls, &phone, true, false, noon), None);
    assert_eq!(refusal(&calls, &phone, true, true, late), None, "quiet hours never hold back a call you asked for");
    assert_eq!(refusal(&on(), &phone, true, false, late), None, "no quiet hours set");
    for why in [Why::Off, Why::NoPhone, Why::Quiet, Why::Busy, Why::Missed, Why::Declined, Why::NotReady, Why::CantRing] {
        assert!(why.note().contains("Inbox"), "{why:?} says what to do instead");
    }
}

#[tokio::test]
async fn an_employee_rings_you_talk_interrupt_drop_come_back_and_hang_up() {
    let (f, _, remote, mut app) = linked("call-talk").await;
    app.rings_at("r1").await;
    let voice = Hummer::hearing(&["Go ahead", "Which shop", "Yes, do it", "And tell Tom"]);
    let calls = Calls::new(remote, Arc::new(Loaded(voice)), f.dir.clone(), "1.0.0".into());
    let mut live = calls.ring(ada(), "reuben", "Two orders came in twice".into(), "run-1".into(), "Hi, it is Ada.".into()).await.ok().unwrap();
    assert_eq!(calls.ring(ada(), "reuben", "Again".into(), "run-2".into(), "Hi.".into()).await.err(), Some(Why::Busy));

    let mut phone = Handset::join(&f.dir).await;
    let ring = phone.rings().await;
    assert_eq!((&ring["who"], &ring["about"], &ring["run"]), (&json!({ "id": "ada", "name": "Ada", "title": "Shop manager" }), &json!("Two orders came in twice"), &json!("run-1")));
    phone.pick_up(true).await;
    assert_eq!(phone.until("say").await, json!({ "t": "say", "n": 1, "text": "Hi, it is Ada." }));
    phone.until_quiet().await;
    assert!((600..=760).contains(&phone.heard_ms), "14 characters of 50 ms: {}", phone.heard_ms);

    phone.say().await;
    assert_eq!(phone.until("heard").await["text"], "Go ahead");
    let Action::Answer(Answer::Said { said, locked: true, .. }) = action(&mut live).await else { panic!("the tool is answered") };
    assert_eq!(said, "Go ahead");

    write(&live, "Two orders came in twice from v2.5 of the shop. I can refund one of them now, or wait for you.");
    assert_eq!(phone.until("say").await["text"], "Two orders came in twice from v2.5 of the shop.");
    phone.listen(900).await;
    phone.say().await;
    phone.until("flush").await;
    assert_eq!(phone.until("heard").await["text"], "Which shop");
    let Action::Steer { said, note: Some(note) } = action(&mut live).await else { panic!("the run is told") };
    assert!(said == "Which shop" && note.contains("They spoke over you"), "{note}");
    assert_eq!(phone.until("say").await["text"], "Okay.", "a quick word while they think");

    write(&live, "I can also wait.");
    let _ = live.events.send(Event::Taken);
    write(&live, "The one in Leeds. Shall I refund it?");
    assert_eq!(phone.until("say").await["text"], "The one in Leeds.", "nothing about what they said before");
    let call = phone.call.clone();
    drop(phone);
    let mut phone = Handset::join(&f.dir).await;
    phone.send(FromPhone::Resume { call: call.clone() }).await;
    let mut said = vec![];
    while said.last().is_none_or(|s| s != "Shall I refund it?") {
        said.push(phone.until("say").await["text"].as_str().unwrap().to_string());
    }
    phone.until_quiet().await;
    phone.say().await;
    assert_eq!(action(&mut live).await, Action::Steer { said: "Yes, do it".into(), note: None });

    phone.say_and_pause(300).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    phone.send(FromPhone::Hangup { call: call.clone() }).await;
    assert_eq!(phone.until_end().await, Ending::Done);
    let Action::Steer { said, .. } = action(&mut live).await else { panic!("the run gets the last words") };
    assert_eq!(said, "And tell Tom", "though you hung up before your turn was over");
    let Action::Over(Some(told)) = action(&mut live).await else { panic!("the run is told") };
    assert!(told.starts_with("They hung up."), "{told}");
    assert!(live.actions.recv().await.is_none(), "nothing after the end");
}

#[tokio::test]
async fn a_closed_phone_is_rung_once_and_the_call_it_joins_is_the_one_it_was_rung_for() {
    let (relay, mut pushes) = fake_relay_and_pushes().await;
    let (f, _, remote, mut app) = linked_through(relay, "call-ring").await;
    let calls = Calls::new(remote, Arc::new(Loaded(Hummer::hearing(&[]))), f.dir.clone(), "1.0.0".into());
    let ring = || calls.ring(ada(), "reuben", "The sale".into(), "run-1".into(), "Hi.".into());
    assert_eq!((calls.refusal(&on(), true, 0), ring().await.err()), (Some(Why::CantRing), Some(Why::CantRing)));

    app.rings_at("r1").await;
    assert_eq!(calls.refusal(&on(), true, 0), None);
    let mut live = ring().await.ok().unwrap();
    let push = tokio::time::timeout(Duration::from_secs(10), pushes.recv()).await.expect("the phone is rung").unwrap();
    let mut phone = Handset::join(&f.dir).await;
    phone.rings().await;
    assert_eq!(push, json!({ "platform": "ios", "token": "r1", "sandbox": true, "ring": { "call": phone.call, "name": "Ada" } }));
    phone.send(FromPhone::Decline { call: phone.call.clone() }).await;
    assert_eq!(action(&mut live).await, Action::Answer(Answer::Not(Why::Declined)));
    assert!(pushes.try_recv().is_err(), "one ring for one call");
}

#[tokio::test]
async fn a_ring_the_relay_does_not_take_ends_the_call_at_once() {
    let (relay, _pushes) = fake_relay_and_pushes().await;
    let (f, _, remote, mut app) = linked_through(relay, "call-no-ring").await;
    for (status, why) in [("400", Why::NoPhone), ("429", Why::NoPhone), ("502", Why::NoPhone), ("503", Why::NoPhone), ("410", Why::CantRing)] {
        app.rings_at(status).await;
        let calls = Calls::new(remote.clone(), Arc::new(Loaded(Hummer::hearing(&[]))), f.dir.clone(), "1.0.0".into());
        let mut live = calls.ring(ada(), "reuben", "The sale".into(), "run-1".into(), "Hi.".into()).await.ok().unwrap();
        assert_eq!(action(&mut live).await, Action::Answer(Answer::Not(why)), "{status}");
        assert_eq!(action(&mut live).await, Action::Over(None), "{status}");
    }
    crate::remote::tests::wait_for(&remote, |s| !s.can_ring).await;
}

/// Voice files that come in when the test says so.
struct Coming(watch::Sender<ModelState>);

impl Models for Coming {
    fn subscribe(&self) -> watch::Receiver<ModelState> {
        self.0.subscribe()
    }

    fn fetch(&self) {}

    fn stop(&self) {}

    fn load(&self, _voice: &str) -> BoxFuture<'static, Result<Arc<dyn Voice>>> {
        unreachable!("nobody calls")
    }
}

/// A voice that loads between the first and the second time the test waits at the barrier.
struct Loading(Arc<Barrier>);

impl Models for Loading {
    fn subscribe(&self) -> watch::Receiver<ModelState> {
        watch::channel(ModelState::Ready).1
    }

    fn fetch(&self) {}

    fn stop(&self) {}

    fn load(&self, _voice: &str) -> BoxFuture<'static, Result<Arc<dyn Voice>>> {
        let barrier = self.0.clone();
        Box::pin(async move {
            barrier.wait().await;
            barrier.wait().await;
            Ok(Hummer::hearing(&[]) as Arc<dyn Voice>)
        })
    }
}

#[tokio::test]
async fn a_phone_that_goes_while_the_voice_loads_is_not_rung() {
    let (relay, mut pushes) = fake_relay_and_pushes().await;
    let (f, _, remote, mut app) = linked_through(relay, "call-gone").await;
    app.rings_at("r1").await;
    let loading = Arc::new(Barrier::new(2));
    let calls = Calls::new(remote.clone(), Arc::new(Loading(loading.clone())), f.dir.clone(), "1.0.0".into());
    let ring = || calls.ring(ada(), "reuben", "The sale".into(), "run-1".into(), "Hi.".into());

    let (rang, ()) = tokio::join!(ring(), async {
        loading.wait().await;
        assert_eq!(app.call("ring_forget", json!({}), None).await["ok"], true);
        loading.wait().await;
    });
    assert_eq!(rang.err(), Some(Why::CantRing));
    let (rang, ()) = tokio::join!(ring(), async {
        loading.wait().await;
        remote.unpair().await.unwrap();
        loading.wait().await;
    });
    assert_eq!(rang.err(), Some(Why::NoPhone));
    assert!(pushes.try_recv().is_err());
}

/// The ids of the team members the phone may offer a call from.
async fn who_can_ring(app: &mut Phone) -> Vec<String> {
    let team = app.call("team", json!({}), None).await["ret"].clone();
    team.as_array().unwrap().iter().filter(|m| m["calls"] == true).map(|m| m["id"].as_str().unwrap().into()).collect()
}

#[tokio::test]
async fn the_phone_lists_who_can_ring_and_hears_when_the_voice_is_here() {
    let (f, _, remote, mut app) = linked("call-team").await;
    let files = Arc::new(Coming(watch::channel(ModelState::Missing { total: 1 }).0));
    f.office.set_calls(Calls::new(remote, files.clone(), f.dir.clone(), "1.0.0".into()));
    let settings = |calls: CallSettings| AppSettings { calls, ..f.office.settings().unwrap() };

    f.office.save_settings(settings(on())).unwrap();
    assert!(who_can_ring(&mut app).await.is_empty(), "no voice yet");
    files.0.send_replace(ModelState::Fetching { done: 1, total: 2 });
    files.0.send_replace(ModelState::Ready);
    assert_eq!(app.event().await["what"], json!(["team"]));
    assert_eq!(who_can_ring(&mut app).await, std::slice::from_ref(&f.ada), "not you or the people you added");

    f.office.save_settings(settings(CallSettings::default())).unwrap();
    assert!(who_can_ring(&mut app).await.is_empty(), "calls are off");
}

#[tokio::test]
async fn unlinking_the_phone_ends_its_call_and_frees_the_line() {
    let (f, _, remote, mut app) = linked("call-unlink").await;
    app.rings_at("r1").await;
    let calls = Calls::new(remote.clone(), Arc::new(Loaded(Hummer::hearing(&["Go ahead"]))), f.dir.clone(), "1.0.0".into());
    assert_eq!(calls.refusal(&on(), false, 0), None);
    let mut live = calls.ring(ada(), "reuben", "The sale".into(), "run-1".into(), "Hi.".into()).await.ok().unwrap();
    let mut phone = Handset::join(&f.dir).await;
    phone.rings().await;
    phone.pick_up(false).await;
    phone.until_quiet().await;
    phone.say().await;
    assert!(matches!(action(&mut live).await, Action::Answer(Answer::Said { locked: false, .. })));
    remote.unpair().await.unwrap();
    let Action::Over(Some(told)) = action(&mut live).await else { panic!("the run is told") };
    assert!(told.contains("not linked"), "{told}");
    assert_eq!(calls.refusal(&on(), true, 0), Some(Why::NoPhone));
    assert_eq!(calls.ring(ada(), "reuben", "The sale".into(), "run-1".into(), "Hi.".into()).await.err(), Some(Why::NoPhone));
}

#[tokio::test]
async fn a_voice_that_crashes_ends_its_call_and_the_employee_is_told() {
    let (f, _, remote, mut app) = linked("call-crash").await;
    app.rings_at("r1").await;
    let calls = Calls::new(remote, Arc::new(Apart(f.dir.clone())), f.dir.clone(), "1.0.0".into());
    let mut live = calls.ring(ada(), "stand-in", "The sale".into(), "run-1".into(), "Hi.".into()).await.ok().unwrap();
    let mut phone = Handset::join(&f.dir).await;
    phone.rings().await;
    phone.pick_up(false).await;
    phone.until_quiet().await;
    phone.say().await;
    assert!(matches!(action(&mut live).await, Action::Answer(Answer::Said { .. })));
    write(&live, "Crash.");
    assert_eq!(phone.until_end().await, Ending::Failed);
    let Action::Over(Some(told)) = action(&mut live).await else { panic!("the run is told") };
    assert!(told.contains("stopped working"), "{told}");
    assert!(live.actions.recv().await.is_none());
    assert!(calls.ring(ada(), "stand-in", "Again".into(), "run-2".into(), "Hi.".into()).await.is_ok(), "the next call has a voice again");
}

#[tokio::test]
async fn turning_calls_off_says_goodbye_and_leaves_nothing_running() {
    let (f, _, remote, mut app) = linked("call-off").await;
    app.rings_at("r1").await;
    let calls = Calls::new(remote, Arc::new(Apart(f.dir.clone())), f.dir.clone(), "1.0.0".into());
    let mut live = calls.ring(ada(), "stand-in", "The sale".into(), "run-1".into(), "Hi.".into()).await.ok().unwrap();
    let mut phone = Handset::join(&f.dir).await;
    phone.rings().await;
    phone.pick_up(false).await;
    phone.until_quiet().await;
    phone.say().await;
    assert!(matches!(action(&mut live).await, Action::Answer(Answer::Said { .. })));
    calls.stop();
    assert_eq!(phone.until("say").await["text"], "Calls were just turned off, so I have to go.");
    assert_eq!(phone.until_end().await, Ending::Done);
    let Action::Over(Some(told)) = action(&mut live).await else { panic!("the run is told") };
    assert!(told.contains("turned calls off"), "{told}");
    until_here(&f.dir, false).await;

    let loading = calls.ring(ada(), "slow", "The sale".into(), "run-2".into(), "Hi.".into());
    let (rang, ()) = tokio::join!(loading, async {
        until_here(&f.dir, true).await;
        calls.stop();
    });
    assert_eq!(rang.err(), Some(Why::Off), "nor does one ring that was about to");
    until_here(&f.dir, false).await;
}

/// What Ada says on `calls_e2e`'s call, one message each time you have spoken.
const SCRIPT: [&str; 3] = [
    "Two orders came in twice this morning, both from the shop in Leeds. The first is 40 dollars and the second is 65. I can refund them now, or hold them until you have had a look. Which would you like?",
    "So I refund both orders and write to the two customers. Is that right?",
    "Good, I will do that now. Is there anything else?",
];

/// Rings the phone paired through the relay at `OMEGASTAR_RELAY` with the app's own voice and holds `SCRIPT` with you, no
/// employee needed. `OMEGASTAR_CALL_DIR` keeps the pairing and the voice's files for the next time. With
/// `OMEGASTAR_CALL_HUM` it hums in place of speaking, and hears words that are made up.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a relay and a phone: OMEGASTAR_RELAY=<host[:port]> OMEGASTAR_CALL_DIR=<folder> cargo test --locked calls_e2e -- --ignored --nocapture"]
async fn calls_e2e() {
    let scratch = crate::fixtures::temp_dir("calls-e2e");
    let dir = std::env::var_os("OMEGASTAR_CALL_DIR").map_or_else(|| scratch.to_path_buf(), PathBuf::from);
    std::fs::create_dir_all(&dir).unwrap();
    let models: Arc<dyn Models> = match std::env::var_os("OMEGASTAR_CALL_HUM") {
        Some(_) => Arc::new(Loaded(Hummer::hearing(&["Go ahead", "Refund both", "Yes", "No, bye"]))),
        None => super::models(&dir),
    };
    let remote = Remote::new(std::env::var("OMEGASTAR_RELAY").expect("set OMEGASTAR_RELAY to the relay to ring through"));
    remote.start(crate::fixtures::open_office(&dir).await);

    let mut voice = models.subscribe();
    models.fetch();
    let mut shown = String::new();
    while *voice.borrow_and_update() != ModelState::Ready {
        let now = match &*voice.borrow() {
            ModelState::Failed { message } => panic!("no voice: {message}"),
            ModelState::Fetching { done, total } => format!("VOICE {}%", done * 100 / total.max(&1)),
            other => format!("VOICE {other:?}"),
        };
        if now != shown {
            println!("{now}");
            shown = now;
        }
        voice.changed().await.unwrap();
    }
    if store::load(&dir).is_none() {
        println!("PAIR_LINK {}", remote.pair_start().await.unwrap().link);
    }
    let mut status = remote.subscribe();
    status.wait_for(|s| s.paired_at.is_some()).await.unwrap();
    println!("PAIRED {}", dir.join(store::FILE).display());
    status.wait_for(|s| s.can_ring).await.unwrap();

    let calls = Calls::new(remote, models, dir, "0.0.0".into());
    let first = "Hi, it's Ada. Two orders came in twice. Do you have a minute?";
    let mut live = calls.ring(ada(), "reuben", "Two orders came in twice".into(), "calls-e2e".into(), first.into()).await.unwrap_or_else(|why| panic!("no ring: {}", why.note()));
    let started = std::time::Instant::now();
    println!("RINGING");
    let mut script = SCRIPT.iter();
    while let Some(action) = live.actions.recv().await {
        println!("{:>7.2} s  {action:?}", started.elapsed().as_secs_f32());
        if !matches!(action, Action::Answer(Answer::Said { .. }) | Action::Steer { .. } | Action::Stay { .. }) {
            continue;
        }
        match script.next() {
            Some(message) => write(&live, message),
            None => live.events.send(Event::HangUp("Alright, talk soon. Bye.".into())).unwrap(),
        }
    }
    println!("OVER");
}
