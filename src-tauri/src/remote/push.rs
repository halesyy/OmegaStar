//! What goes to the paired phone through Apple or Google. A push sends the relay only its title, which the relay gives a
//! body, and a failed one is logged and dropped. A ring sends the call's id and who is calling.

use super::store::PushTarget;
use crate::log::log;
use serde_json::{json, Value};
use std::time::Duration;

/// The longest title a push carries, in characters.
pub const MAX_TITLE: usize = 120;
/// The longest name a ring carries, in characters.
const MAX_NAME: usize = 60;

/// What came of a ring.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Rang {
    /// Apple or Google has it, and wakes the phone.
    Sent,
    /// The phone no longer rings there.
    Gone,
    /// The relay, Apple or Google did not take it.
    Failed,
}

/// The title as sent: cut to `MAX_TITLE` characters.
fn title_of(title: &str) -> String {
    title.chars().take(MAX_TITLE).collect()
}

/// Sends `title` to `target` through the relay's push route at `url`. True when the relay says the token no longer
/// works, so it is forgotten.
pub async fn send(client: &reqwest::Client, url: &str, target: &PushTarget, title: &str) -> bool {
    match post(client, url, target, "title", json!(title_of(title))).await {
        Ok(200..=299) => false,
        Ok(410) => true,
        Ok(code) => {
            log!("phone push dropped: the relay answered HTTP {code}");
            false
        }
        Err(e) => {
            log!("phone push failed: {e}");
            false
        }
    }
}

/// Rings `target` through the relay's push route at `url`.
pub async fn ring(client: &reqwest::Client, url: &str, target: &PushTarget, call: &str, name: &str) -> Rang {
    let name: String = name.chars().take(MAX_NAME).collect();
    match post(client, url, target, "ring", json!({ "call": call, "name": name })).await {
        Ok(204) => Rang::Sent,
        Ok(410) => Rang::Gone,
        Ok(code) => {
            log!("call: the phone was not rung: the relay answered HTTP {code}");
            Rang::Failed
        }
        Err(e) => {
            log!("call: the phone was not rung: {e}");
            Rang::Failed
        }
    }
}

/// Posts `value` under `key` for `target`, and answers with the relay's HTTP status.
async fn post(client: &reqwest::Client, url: &str, target: &PushTarget, key: &str, value: Value) -> Result<u16, reqwest::Error> {
    let body = json!({ "platform": target.platform, "token": target.token, "sandbox": target.sandbox, key: value });
    let sent = client.post(url).json(&body).timeout(Duration::from_secs(15)).send().await;
    sent.map(|res| res.status().as_u16()).map_err(reqwest::Error::without_url)
}

#[cfg(test)]
mod tests {
    use super::*;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// A push route on this computer that answers one request with `status`.
    async fn answering(status: &'static str) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let _ = s.read(&mut [0; 4096]).await;
            let _ = s.write_all(format!("HTTP/1.1 {status}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").as_bytes()).await;
        });
        format!("http://{addr}/v1/push")
    }

    #[tokio::test]
    async fn only_a_410_forgets_the_token() {
        let client = crate::proxy::client();
        let target = PushTarget { platform: "ios".into(), token: "t1".into(), sandbox: false };
        for (status, gone) in [("204 No Content", false), ("410 Gone", true), ("429 Too Many Requests", false), ("500 Internal Server Error", false)] {
            assert_eq!(send(&client, &answering(status).await, &target, "Ada needs you").await, gone, "{status}");
        }
    }

    #[tokio::test]
    async fn only_a_204_rings_the_phone() {
        let client = crate::proxy::client();
        let target = PushTarget { platform: "android".into(), token: "t1".into(), sandbox: false };
        for (status, rang) in [
            ("204 No Content", Rang::Sent),
            ("200 OK", Rang::Failed),
            ("400 Bad Request", Rang::Failed),
            ("410 Gone", Rang::Gone),
            ("429 Too Many Requests", Rang::Failed),
            ("502 Bad Gateway", Rang::Failed),
            ("503 Service Unavailable", Rang::Failed),
        ] {
            assert_eq!(ring(&client, &answering(status).await, &target, "c1", "Ada").await, rang, "{status}");
        }
        assert_eq!(ring(&client, "http://127.0.0.1:1/v1/push", &target, "c1", "Ada").await, Rang::Failed, "no relay there");
    }

    #[test]
    fn titles_are_cut_to_120_characters() {
        assert_eq!(title_of("Ada needs you"), "Ada needs you");
        let long = "é".repeat(200);
        assert_eq!(title_of(&long).chars().count(), MAX_TITLE);
    }
}
