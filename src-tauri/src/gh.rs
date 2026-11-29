//! The GitHub CLI (`gh`), which OmegaStar uses to see whether a pull request an employee is waiting on was merged or
//! closed (`wake_on_pr`). Found the way `claude` is: the login shell's PATH, then the usual install folders.

use crate::model::{PrEnd, PrState, Ts};
use serde_json::Value;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

/// How long one `gh pr view` may take before it counts as failed.
const GH_LIMIT: Duration = Duration::from_secs(30);
/// The exit code gh gives when it is not signed in.
const SIGNED_OUT_EXIT: i32 = 4;

/// Why gh could not say how a pull request stands.
#[derive(Debug, Clone, PartialEq)]
pub enum GhError {
    /// gh is not installed, or not where OmegaStar looks.
    Missing,
    /// gh is installed but not signed in to GitHub.
    SignedOut,
    /// Anything else: offline, rate limited, no such pull request, too slow, or an answer OmegaStar cannot read. What
    /// went wrong, in gh's own words when it gave any.
    Failed(String),
}

impl std::fmt::Display for GhError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GhError::Missing => f.write_str("gh is not installed"),
            GhError::SignedOut => f.write_str("gh is not signed in"),
            GhError::Failed(m) => f.write_str(m),
        }
    }
}

/// Asks GitHub how a pull request stands: the seam tests fake.
pub trait Gh: Send + Sync {
    /// How the pull request at `url` ended, or `None` while it is still open.
    fn ended(&self, url: &str) -> impl std::future::Future<Output = Result<Option<PrEnd>, GhError>> + Send;
}

/// The real GitHub CLI on this computer.
pub struct Cli;

impl Gh for Cli {
    async fn ended(&self, url: &str) -> Result<Option<PrEnd>, GhError> {
        let gh = locate().ok_or(GhError::Missing)?;
        let mut c = crate::claude::command(&gh);
        c.args(["pr", "view", url, "--json", "state,mergedAt,closedAt"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let out = match tokio::time::timeout(GH_LIMIT, c.output()).await {
            Err(_) => return Err(GhError::Failed(format!("gh took longer than {} seconds", GH_LIMIT.as_secs()))),
            Ok(Err(e)) if e.kind() == std::io::ErrorKind::NotFound => return Err(GhError::Missing),
            Ok(Err(e)) => return Err(GhError::Failed(e.to_string())),
            Ok(Ok(out)) => out,
        };
        if out.status.code() == Some(SIGNED_OUT_EXIT) {
            return Err(GhError::SignedOut);
        }
        if !out.status.success() {
            let said = String::from_utf8_lossy(&out.stderr);
            return Err(GhError::Failed(crate::claude::clip(&crate::claude::one_line(&said), 300)));
        }
        parse_view(&String::from_utf8_lossy(&out.stdout))
    }
}

/// Where gh is: on the login shell's PATH, else in Homebrew's, the system's or the Windows installer's folder.
fn locate() -> Option<PathBuf> {
    let found = match crate::claude::child_path() {
        Some(path) => which::which_in("gh", Some(path), std::env::current_dir().unwrap_or_default()).ok(),
        None => which::which("gh").ok(),
    };
    found.or_else(|| fallback_locations().into_iter().find(|p| p.is_file()))
}

/// The usual places gh is installed when the PATH an app gets does not reach them.
fn fallback_locations() -> Vec<PathBuf> {
    if cfg!(windows) {
        let programs = std::env::var_os("ProgramFiles").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Program Files"));
        return vec![programs.join("GitHub CLI").join("gh.exe")];
    }
    ["/opt/homebrew/bin/gh", "/usr/local/bin/gh", "/usr/bin/gh", "/home/linuxbrew/.linuxbrew/bin/gh", "/snap/bin/gh"].into_iter().map(PathBuf::from).collect()
}

/// What `gh pr view --json state,mergedAt,closedAt` printed, as how the pull request ended. Pure.
fn parse_view(out: &str) -> Result<Option<PrEnd>, GhError> {
    let v: Value = serde_json::from_str(out.trim()).map_err(|e| GhError::Failed(format!("gh gave an answer OmegaStar cannot read: {e}")))?;
    let at = |k: &str| v.get(k).and_then(Value::as_str).and_then(|s| s.parse::<Ts>().ok());
    let (state, at) = match v.get("state").and_then(Value::as_str) {
        Some("OPEN") => return Ok(None),
        Some("MERGED") => (PrState::Merged, at("mergedAt")),
        Some("CLOSED") => (PrState::Closed, at("closedAt")),
        other => return Err(GhError::Failed(format!("gh gave an unknown pull request state: {}", other.unwrap_or("none")))),
    };
    Ok(Some(PrEnd { state, at: at.unwrap_or_else(chrono::Utc::now) }))
}

/// A pull request on GitHub, from its address.
#[derive(Debug, Clone, PartialEq)]
pub struct PrLink {
    /// The account or organisation the repository belongs to.
    pub owner: String,
    /// The repository's name.
    pub repo: String,
    /// The pull request's number in that repository.
    pub number: u64,
}

impl PrLink {
    /// Reads `https://github.com/<owner>/<repo>/pull/<number>`, with or without `www.`, `http`, a tab such as
    /// `/files`, a query or a fragment. `None` for anything else. Pure.
    pub fn parse(url: &str) -> Option<PrLink> {
        let rest = url.trim().strip_prefix("https://").or_else(|| url.trim().strip_prefix("http://"))?;
        let rest = rest.split(['?', '#']).next()?;
        let mut parts = rest.split('/');
        let host = parts.next()?.to_ascii_lowercase();
        if host != "github.com" && host != "www.github.com" {
            return None;
        }
        let name = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
        let (owner, repo) = (parts.next().filter(|s| name(s))?, parts.next().filter(|s| name(s))?);
        if parts.next()? != "pull" {
            return None;
        }
        let number = parts.next().filter(|n| n.chars().all(|c| c.is_ascii_digit()))?.parse().ok().filter(|n| *n > 0)?;
        Some(PrLink { owner: owner.to_string(), repo: repo.to_string(), number })
    }

    /// Its address, written the one way OmegaStar stores it.
    pub fn url(&self) -> String {
        format!("https://github.com/{}/{}/pull/{}", self.owner, self.repo, self.number)
    }

    /// How people write it: `owner/repo#number`.
    pub fn name(&self) -> String {
        format!("{}/{}#{}", self.owner, self.repo, self.number)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pull_request_address_reads_however_it_was_copied() {
        let want = PrLink { owner: "acme".into(), repo: "shop.web".into(), number: 12 };
        for url in [
            "https://github.com/acme/shop.web/pull/12",
            "http://www.github.com/acme/shop.web/pull/12/files",
            " https://GitHub.com/acme/shop.web/pull/12?w=1#discussion ",
        ] {
            assert_eq!(PrLink::parse(url).as_ref(), Some(&want), "{url}");
        }
        assert_eq!(want.url(), "https://github.com/acme/shop.web/pull/12");
    }

    #[test]
    fn anything_but_a_github_pull_request_address_is_refused() {
        for url in [
            "",
            "acme/shop#12",
            "https://github.com/acme/shop",
            "https://github.com/acme/shop/issues/12",
            "https://github.com/acme/shop/pull/",
            "https://github.com/acme/shop/pull/0",
            "https://github.com/acme/shop/pull/12abc",
            "https://gitlab.com/acme/shop/pull/12",
            "https://github.com.example/acme/shop/pull/12",
            "ftp://github.com/acme/shop/pull/12",
        ] {
            assert_eq!(PrLink::parse(url), None, "{url}");
        }
    }

    #[test]
    fn gh_answers_read_as_open_merged_or_closed_with_when() {
        assert_eq!(parse_view(r#"{"closedAt":null,"mergedAt":null,"state":"OPEN"}"#), Ok(None));
        let merged = parse_view(r#"{"closedAt":"2026-11-28T20:43:36Z","mergedAt":"2026-11-28T20:43:36Z","state":"MERGED"}"#).unwrap().unwrap();
        assert_eq!((merged.state, merged.at.to_rfc3339()), (PrState::Merged, "2026-11-28T20:43:36+00:00".to_string()));
        let closed = parse_view(r#"{"closedAt":"2026-11-27T01:00:00Z","mergedAt":null,"state":"CLOSED"}"#).unwrap().unwrap();
        assert_eq!((closed.state, closed.at.to_rfc3339()), (PrState::Closed, "2026-11-27T01:00:00+00:00".to_string()));
        assert!(matches!(parse_view("not json"), Err(GhError::Failed(_))));
        assert!(matches!(parse_view(r#"{"state":"DRAFT"}"#), Err(GhError::Failed(_))));
    }
}
