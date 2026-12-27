//! Ubuntu's rule against the sandbox Codex puts a Supervised employee in: whether this computer has it, and what
//! Codex says when it is what stopped them. The rule stays after Ubuntu allows the sandbox, so only Codex can say.
use super::*;

/// Whether this computer runs with the rule. The file is Ubuntu's own, and missing everywhere else.
pub(super) fn restricts() -> bool {
    std::fs::read_to_string("/proc/sys/kernel/apparmor_restrict_unprivileged_userns").is_ok_and(|v| v.trim() == "1")
}

/// Whether `text` is Ubuntu refusing the sandbox. Pure.
pub(super) fn refused(text: &str) -> bool {
    text.contains("bwrap: ") && ["Operation not permitted", "Permission denied"].iter().any(|why| text.contains(why))
}

/// The question `allows` reads the answer to: a command that does nothing, run in Codex's own sandbox.
pub(super) fn probe() -> (&'static str, Value) {
    ("command/exec", json!({ "command": ["true"], "sandboxPolicy": { "type": "readOnly" }, "timeoutMs": 5000 }))
}

/// Whether the sandbox ran `probe`'s command. `None` when the answer doesn't say. Pure.
pub(super) fn allows(answer: Option<&std::result::Result<Value, String>>) -> Option<bool> {
    let done = answer?.as_ref().ok()?;
    match done["exitCode"].as_i64()? {
        0 => Some(true),
        _ if refused(done["stderr"].as_str()?) => Some(false),
        _ => None,
    }
}

/// Why `first_name`'s run didn't start, for the person. The app links "Give Ubuntu permission in Settings". Pure.
pub(super) fn stopped(first_name: &str) -> String {
    format!("Ubuntu stopped {first_name} from starting. Give Ubuntu permission in Settings, then retry.")
}
