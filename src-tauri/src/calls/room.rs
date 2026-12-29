//! The call room: its id and key, both made from the pairing key so nothing new is paired, and what the computer and
//! the phone say in it. The hello and the sealed frames around it are the app link's own (`remote::wire`).

use crate::remote::wire;
use ring::hkdf;
use serde::{Deserialize, Serialize};

const INFO_ROOM: &[u8] = b"omegastar-call v1 room";
const INFO_KEY: &[u8] = b"omegastar-call v1 key";

/// The first byte of a plaintext that is sound. A message is JSON, which starts with `{`.
const SOUND: u8 = 0x01;
/// The most packets one frame of sound carries.
pub const MAX_PACKETS: usize = 3;

/// The call room's id and the key both sides hold for it, from the pairing's `key`.
pub fn room_and_key(key: &[u8; 32]) -> (String, [u8; 32]) {
    let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, &[]).extract(key);
    let expand = |info: &[u8]| {
        let mut out = [0u8; 32];
        prk.expand(&[info], hkdf::HKDF_SHA256).and_then(|okm| okm.fill(&mut out)).expect("32 bytes is a valid HKDF length");
        out
    };
    (wire::encode(&expand(INFO_ROOM)), expand(INFO_KEY))
}

/// The employee who calls, as the phone shows them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Who {
    pub id: String,
    pub name: String,
    pub title: String,
}

/// What the employee is doing, for the phone's screen.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Doing {
    Listening,
    Thinking,
    Speaking,
}

/// Why the computer ended a call.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Ending {
    Done,
    Missed,
    Failed,
}

/// A message the computer sends in the call room.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "camelCase")]
pub enum ToPhone {
    Ring { call: String, who: Who, about: String, run: String },
    /// The `n`th sentence, whose sound starts with the next frame.
    Say { n: u32, text: String },
    /// What you were heard to say.
    Heard { text: String },
    Now { is: Doing },
    /// Drop the sound still waiting to play.
    Flush,
    End { call: String, why: Ending },
}

/// A message the phone sends in the call room.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "camelCase")]
pub enum FromPhone {
    Ringing { call: String },
    Answer { call: String, locked: bool },
    /// Its sound is running, so the employee may speak.
    Ready { call: String },
    Decline { call: String },
    Locked { locked: bool },
    Hangup { call: String },
    /// It is back after losing the link.
    Resume { call: String },
}

/// One frame of sound: up to `MAX_PACKETS` Opus packets of 20 ms, numbered from 0 on each side of a call.
#[derive(Clone, Debug, PartialEq)]
pub struct Sound {
    pub seq: u32,
    pub packets: Vec<Vec<u8>>,
}

impl Sound {
    /// The plaintext that carries it.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = vec![SOUND];
        out.extend_from_slice(&self.seq.to_be_bytes());
        for packet in &self.packets {
            let len = u16::try_from(packet.len()).expect("an Opus packet is at most 1,275 bytes");
            out.extend_from_slice(&len.to_be_bytes());
            out.extend_from_slice(packet);
        }
        out
    }

    /// The sound in the plaintext after its first byte, if that is what it is.
    pub fn parse(bytes: &[u8]) -> Option<Sound> {
        let (seq, mut rest) = bytes.split_first_chunk::<4>()?;
        let mut packets = vec![];
        while !rest.is_empty() {
            let (len, after) = rest.split_first_chunk::<2>()?;
            let (packet, after) = after.split_at_checked(u16::from_be_bytes(*len) as usize)?;
            packets.push(packet.to_vec());
            rest = after;
        }
        (1..=MAX_PACKETS).contains(&packets.len()).then(|| Sound { seq: u32::from_be_bytes(*seq), packets })
    }
}

/// What one opened frame from the phone holds.
#[derive(Clone, Debug, PartialEq)]
pub enum Opened {
    Message(FromPhone),
    Sound(Sound),
}

/// Reads an opened frame. `None` for one this build does not know, which is passed over.
pub fn read(plaintext: &[u8]) -> Option<Opened> {
    match plaintext.split_first()? {
        (&SOUND, rest) => Sound::parse(rest).map(Opened::Sound),
        _ => serde_json::from_slice(plaintext).ok().map(Opened::Message),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn unhex(text: &str) -> Vec<u8> {
        (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap()).collect()
    }

    /// The 32 bytes a field of the vectors holds in hex.
    fn key(v: &Value, field: &str) -> [u8; 32] {
        unhex(v[field].as_str().unwrap()).try_into().unwrap()
    }

    /// The vectors both apps check themselves against. They were worked out once with another implementation of HKDF,
    /// X25519 and AES-GCM, from the fixed inputs of `remote/vectors.json`.
    fn vectors() -> Value {
        serde_json::from_str(include_str!("vectors.json")).unwrap()
    }

    #[test]
    fn the_room_and_key_from_a_pairing_match_the_shared_vectors() {
        let v = vectors();
        let (room, call_key) = room_and_key(&wire::decode32(v["pairingKey"].as_str().unwrap()).unwrap());
        assert_eq!(room, v["callRoom"].as_str().unwrap());
        assert_eq!(wire::encode(&call_key), v["callKey"].as_str().unwrap());
    }

    #[test]
    fn a_session_in_the_call_room_seals_the_shared_frames() {
        let v = vectors();
        let hello = |field: &str| v[field].as_str().unwrap().as_bytes().to_vec();
        let call_key = wire::decode32(v["callKey"].as_str().unwrap()).unwrap();
        let (k_phone, k_laptop) = wire::derive(&call_key, &key(&v, "shared"), &hello("phoneHello"), &hello("laptopHello"));
        assert_eq!((hex(&k_phone), hex(&k_laptop)), (v["kPhone"].as_str().unwrap().into(), v["kLaptop"].as_str().unwrap().into()));

        let room = v["callRoom"].as_str().unwrap();
        let mut phone = wire::Keys::new(&k_phone, &k_laptop, room);
        let mut laptop = wire::Keys::new(&k_laptop, &k_phone, room);
        for f in v["frames"].as_array().unwrap() {
            let plaintext = unhex(f["plaintext"].as_str().unwrap());
            let (from, to) = if f["from"] == "phone" { (&mut phone, &mut laptop) } else { (&mut laptop, &mut phone) };
            let frame = from.seal(&plaintext);
            assert_eq!(hex(&frame), f["frame"].as_str().unwrap());
            assert_eq!(to.open(&frame).as_deref(), Some(&plaintext[..]));
        }
    }

    #[test]
    fn each_shared_plaintext_reads_as_the_message_or_sound_it_is() {
        let v = vectors();
        let plain = |i: usize| unhex(v["frames"][i]["plaintext"].as_str().unwrap());
        let call = "00000000-0000-4000-8000-000000000001".to_string();
        let sound = |first: u8| Sound { seq: 0, packets: (0..3).map(|n| vec![first + n; 4 + n as usize]).collect() };
        assert_eq!(read(&plain(0)), Some(Opened::Message(FromPhone::Answer { call: call.clone(), locked: true })));
        assert_eq!(read(&plain(1)), Some(Opened::Sound(sound(0x11))));
        assert_eq!(sound(0x11).to_bytes(), plain(1));
        let who = Who { id: "ada".into(), name: "Ada".into(), title: "Head of Growth".into() };
        let ring = ToPhone::Ring { call, who, about: "Approve the launch".into(), run: "run-1".into() };
        assert_eq!(serde_json::to_vec(&ring).unwrap(), plain(2));
        assert_eq!(sound(0x21).to_bytes(), plain(3));
    }

    #[test]
    fn a_damaged_or_unknown_plaintext_is_passed_over() {
        let whole = Sound { seq: 7, packets: vec![vec![1, 2, 3]] }.to_bytes();
        assert!(matches!(read(&whole), Some(Opened::Sound(_))));
        for cut in 0..whole.len() {
            assert_eq!(read(&whole[..cut]), None, "cut at {cut}");
        }
        let four = Sound { seq: 0, packets: vec![vec![1]; 4] }.to_bytes();
        assert_eq!(read(&four), None);
        assert_eq!(read(br#"{"t":"wave"}"#), None);
    }
}
