//! The check on the message a run ends with. Claude Code asks for it before the run ends (the `Stop` hook in the run's
//! settings), and a message longer than its reader takes in at once goes back, one time, to be written again.

use super::*;
use serde::{Deserialize, Serialize};

/// Who reads the message, which says how long it may be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Closing {
    /// The next message in a conversation with you.
    Conversation,
    /// One line in your Inbox.
    Report,
}

/// The limit applies to the preview in a report. Chats can explain a decision in full.
const REPORT_CHARS: usize = 300;

impl Closing {
    /// How `run` closes, when its length is OmegaStar's to check. A quiet run, work for a colleague or a manager and a
    /// review follow rules of their own.
    pub fn of(s: &Snapshot, run: &Run) -> Option<Self> {
        match run.kind {
            RunKind::Manual | RunKind::Scheduled { quiet: false, review: false, office: false, .. } if !s.manager_is_agent => Some(Self::Report),
            _ => None,
        }
    }

    /// The hook that asks `mcp::closing` about it.
    pub(super) fn hook(self, mcp_url: &str) -> Value {
        json!({ "type": "http", "url": format!("{mcp_url}/closing/{}", json!(self).as_str().unwrap_or_default()), "timeout": 10 })
    }

    /// What a run that ends with `text` is told, when that is too long for `ceo` to take in at once.
    pub fn too_long(self, text: &str, ceo: &str) -> Option<String> {
        match self {
            Self::Conversation => None, // An older session may still call the hook.
            Self::Report => {
                let chars = to_read(text).join(" ").chars().count();
                (chars > REPORT_CHARS).then(|| {
                    format!(
                        "OmegaStar: that report is not sent yet. It has {chars} characters, and the preview {ceo} sees has at \
most {REPORT_CHARS}, unless this run was asked for a list, a briefing or a text: then send that again, whole, and nothing \
else. If not, write it again in one or two plain sentences: what you changed, decided or found, with the number when there is \
one. Your next message replaces that one, so send only the report and say nothing of this note."
                    )
                })
            }
        }
    }
}

/// The words of `text` its reader has to take in. A text to copy (a code block or a quote), a picture and a link's
/// address are not among them.
fn to_read(text: &str) -> Vec<&str> {
    let mut copied = false;
    text.lines()
        .filter(|line| {
            let line = line.trim_start();
            let fence = line.starts_with("```");
            copied ^= fence;
            !(copied || fence || line.starts_with('>') || line.starts_with("!["))
        })
        .flat_map(str::split_whitespace)
        .filter(|w| !w.starts_with("https://"))
        .map(|w| w.split("](").next().unwrap_or(w))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::claude::fixtures::*;
    use crate::fixtures::scheduled;

    #[test]
    fn only_report_previews_are_shortened() {
        assert_eq!(Closing::Conversation.too_long(&"word ".repeat(200), "Pat"), None);
        assert_eq!(Closing::Report.too_long(&"x".repeat(300), "Pat"), None);
        let told = Closing::Report.too_long(&"x".repeat(301), "Pat").expect("one character over");
        assert!(told.contains("It has 301 characters, and the preview Pat sees has at most 300"), "{told}");
    }

    #[test]
    fn what_they_asked_for_does_not_make_a_message_long() {
        let long = "word ".repeat(200);
        let address = "a".repeat(400);
        let text = format!("Here it is:\n```text\n{long}\n```\n> {long}\n![{long}](/a.png)\nRead [the page](https://a.co/{address}) or https://a.co/{address}");
        assert_eq!(to_read(&text), ["Here", "it", "is:", "Read", "[the", "page", "or"]);
    }

    #[test]
    fn only_a_message_you_read_has_a_length() {
        let mut s = snap();
        let of = |s: &Snapshot, kind| Closing::of(s, &run(kind));
        let answered = |thread| RunKind::Answered { asked_run_id: "r0".into(), from: "e2".into(), task: true, chat: false, thread };
        assert_eq!(of(&s, RunKind::Task { label: "Draft it".into(), from: None, context: String::new() }), None);
        assert_eq!(of(&s, answered(Some("t1".into()))), None);
        assert_eq!(of(&s, answered(None)), None);
        assert_eq!(of(&s, RunKind::Asked { parent_run_id: "r0".into(), asked_by: "e2".into(), task: true }), None);
        assert_eq!(of(&s, scheduled("s1", true)), None);
        assert_eq!(of(&s, scheduled("s1", false)), Some(Closing::Report));
        s.manager_is_agent = true;
        assert_eq!(of(&s, scheduled("s1", false)), None, "it reports to its manager");
    }
}
