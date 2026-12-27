import { LINUX } from "./format.ts";

const WINDOWS = /^Win/.test(navigator.platform);

export const SHELL = WINDOWS ? "PowerShell" : "a terminal";

/** Claude Code's own installer. Linux fetches it with wget: Ubuntu's desktop ships wget but not curl, and the script
 *  downloads with whichever it finds. */
export const INSTALL_CLAUDE = WINDOWS
  ? "irm https://claude.ai/install.ps1 | iex"
  : LINUX
    ? "wget -qO- https://claude.ai/install.sh | bash"
    : "curl -fsSL https://claude.ai/install.sh | bash";

/** Codex's own installer. Linux fetches it with wget, as Claude Code's does. */
export const INSTALL_CODEX = WINDOWS
  ? "irm https://chatgpt.com/codex/install.ps1 | iex"
  : LINUX
    ? "wget -qO- https://chatgpt.com/codex/install.sh | sh"
    : "curl -fsSL https://chatgpt.com/codex/install.sh | sh";

/** `args` run with the program the app found, by its full path (`bare` when none): a new terminal may not have its
 *  folder on PATH yet. */
function withPath(path: string | null, bare: string, args: string): string {
  if (!path) return `${bare} ${args}`;
  // PowerShell reads the curly quotes as single quotes too, so they are doubled like the straight one.
  if (WINDOWS) return /^[\w:\\.-]+$/.test(path) ? `${path} ${args}` : `& '${path.replace(/['\u2018-\u201b]/g, "$&$&")}' ${args}`;
  return /^[\w@%+=:,./-]+$/.test(path) ? `${path} ${args}` : `'${path.replace(/'/g, `'\\''`)}' ${args}`;
}

/** Sign in with the Claude Code the app found. */
export const signInCommand = (path: string | null): string => withPath(path, "claude", "auth login");

/** Sign in with the Codex the app found. */
export const codexSignInCommand = (path: string | null): string => withPath(path, "codex", "login");

/** Has Ubuntu allow the sandbox Codex puts Supervised employees in, with Ubuntu's own rule for it. It installs
 *  bubblewrap because the rule doesn't cover the copy inside Codex. Newer Ubuntu has the rule already, and someone may
 *  have changed theirs, so it is copied only when there is none. The package it comes from is only downloaded: installed,
 *  it also restricts other programs, such as PHP. */
export const ALLOW_UBUNTU =
  "sudo apt update; sudo apt install -y bubblewrap"
  + " && { test -e /etc/apparmor.d/bwrap-userns-restrict"
  + ' || (cd "$(mktemp -d)" && apt download apparmor-profiles && dpkg-deb -x apparmor-profiles_*.deb .'
  + " && sudo install -m 0644 usr/share/apparmor/extra-profiles/bwrap-userns-restrict /etc/apparmor.d/); }"
  + " && sudo apparmor_parser -r /etc/apparmor.d/bwrap-userns-restrict";

/** What setup and Settings say above that command. */
export const UBUNTU_STOPS = `Ubuntu stops Supervised employees from working until you allow them. Run this in ${SHELL} once, then come back.`;

/** The words that link to Settings when Ubuntu stopped a run. Mirrors Rust `ubuntu::stopped`. */
export const UBUNTU_LINK = "Give Ubuntu permission in Settings";
