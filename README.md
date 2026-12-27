<p align="center">
  <img src=".github/assets/banner.png" alt="OmegaStar" width="80%">
</p>

<h3 align="center">Build your $1B one-person company on the Claude Code you've already set up.</h3>

<p align="center">AI agents you can trust to do real work on their own, with no agent know-how. Think who you'd hire and teach them like one. OmegaStar turns what you teach into skills any coding agent can use.</p>

<p align="center">
  <strong>Download:</strong>
  <a href="https://github.com/itsfutsy/OmegaStar/releases/latest">Mac</a> &middot;
  <a href="https://github.com/itsfutsy/OmegaStar/releases/latest">Windows</a> &middot;
  <a href="https://github.com/itsfutsy/OmegaStar/releases/latest">Linux</a>
  <br><sub>Free and open source, in alpha. Needs <a href="https://code.claude.com/docs">Claude Code</a> on a paid Claude plan or an API account.</sub>
</p>

<p align="center"><img src=".github/assets/hero.jpg" alt="The OmegaStar org chart: the owner at the top, and AI employees below with what each one is doing or when they work next" width="100%"></p>

## See it work

A florist hires Juno, an AI sales employee, and teaches it how to quote. The next morning Juno drafts a $720 wedding quote, asks before sending it, and gets the OK from the florist's phone. 71 seconds, with music. The shop is made up, and the app screens are animated, not recorded.

https://github.com/user-attachments/assets/bccb2b97-d2fd-49b0-bd33-dd7582ddc4a6

## How it works

1. **Hire.** Pick a role and describe what a good result looks like. Each employee runs Claude Code in the background (`claude -p`) under your login. After setup you can choose Codex instead, once its CLI is installed and signed in.
2. **Teach.** Give them a task and correct the result in conversation. They write what you taught them into their own skills, in the open [Agent Skills](https://agentskills.io) format, and you can undo their edits.
3. **Hand over.** Say what should happen regularly and when to ask you first. They keep their own schedules, pass work to each other and know which real people to ask.
4. **Answer.** Decisions, questions and new hires come to your Inbox. Your answer goes back to the employee and they carry on.

<p align="center"><img src=".github/assets/teach.jpg" alt="The owner says refunds under $50 are fine from now on, and the employee writes the rule into its refunds skill" width="100%"></p>

New employees are Supervised. On Claude Code, a command or outside tool that needs your permission, other than browser control, waits in the Inbox until you choose **Allow once** or **Always allow**. Employees you switch to Codex don't ask, so keep work you want to approve first on Claude Code.

## Quickstart

1. **Install and sign in to Claude Code** on a paid Claude plan or an API account (`claude auth status` shows `loggedIn: true`).
2. **Download and install** the app from the [latest release](https://github.com/itsfutsy/OmegaStar/releases/latest):
   - **macOS:** the `_aarch64.dmg` for Apple Silicon Macs (M1 and later), or the `_x64.dmg` for Intel Macs.
   - **Windows:** the `-setup.exe`. It isn't signed yet, so Edge may say it "isn't commonly downloaded". Point at that download, click the **...** that appears, choose **Keep**, then click the arrow next to **Delete** and choose **Keep anyway**. If "Windows protected your PC" appears instead, click **More info**, then **Run anyway**.
   - **Linux:** the `.AppImage` (tested on Ubuntu 24.04).
3. **Open your office.** Give your company, name and title, and turn on "Start OmegaStar at login". Closing the window leaves it in the tray, where schedules keep running.
4. **Hire your first employee** from a template, such as Chief of Staff. A conversation opens with an example task ready to edit and send.

Start with one employee and one job, and expect a short training period while you allow the commands and tools they need.

## On your phone

<p align="center"><img src=".github/assets/phone.jpg" alt="Two phone screens: the Inbox list, and a decision waiting for a yes" width="100%"></p>

When an employee needs you, it's right there on your phone. Answer its question or let it use a tool and it picks the work back up. You can also approve a new hire, retry a failed run or message any of them.

Pairing is one scan of the QR code in Settings, with no account or sign-in. Everything between your phone and your computer is encrypted end to end, except a notification's short title, which our relay and Apple or Google can see on its way to your phone. Your computer needs to be awake with OmegaStar open, and one phone pairs with one computer.

The phone app needs a subscription, and that's basically how you support the project.

<a href="https://apps.apple.com/app/id6840424445"><img alt="Download on the App Store" src="https://toolbox.marketingtools.apple.com/api/badges/download-on-the-app-store/black/en-us?size=250x83" height="40" align="middle"></a>
<a href="https://play.google.com/store/apps/details?id=com.abramindustries.omegastar.phone"><img alt="Get it on Google Play" src="https://play.google.com/intl/en_us/badges/static/images/badges/en_badge_web_generic.png" height="60" align="middle"></a>

## FAQ

<details>
<summary><b>How is this different from OpenClaw, Hermes Agent or Paperclip?</b></summary>

OpenClaw and Hermes Agent are personal agents with their own runtime, tools and chat-app gateways, which you set up and maintain. Paperclip is a server and dashboard for running autonomous agent organisations across many agent harnesses, Claude Code and Codex included. OmegaStar is a desktop app that uses the Claude Code or Codex CLI you already have, with nothing to host. The real people you work with sit on the same org chart, without an account. Hermes Agent also learns skills; here, what you teach lands in named skills you can diff and undo.

</details>

<details>
<summary><b>Is it safe to give employees my computer?</b></summary>

Employees run under your login, and on Claude Code there is no sandbox. Supervised employees on Claude Code can read, change and delete files in their own folder and any folder you granted in an earlier version, manage their own schedules and skills, hand work to colleagues, use the tools you've allowed in OmegaStar or in Claude Code itself, and use your signed-in Chrome while browser control is on. Any other command or tool that needs permission waits for you in the Inbox. On Codex they never stop to ask: their commands can read any file you can and use the internet, but change files only in those same folders and temporary folders. Commands you've already allowed in Codex itself, and MCP servers you've set up there, run without that limit. Autonomous employees can run commands across your computer without asking, including commands that delete data.

Browser control and automatic tidying start on. On Claude Code, browser control needs the Claude in Chrome extension and a paid Claude plan, not an API account. On Codex it needs the ChatGPT app and can drive your Mac's other apps too. Change either one, or remove folders and allowed tools, on the employee's page, under **Settings**.

</details>

<details>
<summary><b>What does it cost, and is it allowed on my plan?</b></summary>

The desktop app is free and open source. The phone app needs a subscription. Your chosen provider's plan and usage terms still apply. See [Using it responsibly](#using-it-responsibly) for Claude Code. If you select Codex, check the terms for the account signed in to that CLI.

The sidebar shows your usage limits, and background upkeep waits when usage is high.

</details>

<details>
<summary><b>Does it work with Slack, Jira, email or Teams?</b></summary>

Yes. Employees can use your CLI tools, user-level MCP servers and claude.ai connectors within their permissions. They are told to ask people only when stuck, and to nudge once at most. Those are instructions to the model. The hard stop is Supervised on Claude Code with browser control off: a messaging tool you haven't allowed stays blocked until you approve it.

</details>

<details>
<summary><b>Will it touch my setup or send my data anywhere?</b></summary>

Employees live in OmegaStar's own folder, and OmegaStar has no account, cloud service or telemetry. The one exception is opt-in: pair a phone and it talks to your computer through OmegaStar's relay, sealed end to end, so the only words the relay can read are notification titles. The app also checks GitHub for updates. What employees read and write goes to your chosen provider, as in any Claude Code or Codex session. On Claude Code, your personal skills and plugins stay separate by default. On Codex, employees can also use the skills and plugins you've set up there. To copy skills in, open **Skills** on an employee's page and choose **Import skills**. OmegaStar changes your own skills folder only when you click **Make a company skill** or ask it to move imported originals to the Trash.

</details>

<details>
<summary><b>Who is it not for?</b></summary>

Anyone who wants a general chat bot, an agent that works while your computer is off or asleep, sandboxed agents, or a tool a whole team signs into. It's one person on one computer.

</details>

## Using it responsibly

When you select Claude Code, OmegaStar runs it under your own login, so your use is covered by Anthropic's terms for your plan and its [Usage Policy](https://www.anthropic.com/legal/aup). In particular:

- Use your own account. Don't share a login or run OmegaStar for other people on your subscription.
- You are responsible for what your employees do through their tools, including messages to real people. If you want employees to say they are AI or sign as your assistant, write that on your company page.
- Pro and Max limits assume ordinary, individual use. For heavy or round-the-clock schedules, Claude Code signed in with API billing, or a Team or Enterprise plan, is the better fit.

OmegaStar is an independent project, not affiliated with or endorsed by Anthropic or OpenAI. Claude and Claude Code are trademarks of Anthropic.

## Development

OmegaStar is a native desktop app: a Rust backend (Tauri 2) with a React frontend rendered in the operating system's webview.

<details>
<summary><b>Build it yourself</b></summary>

You need Rust (stable), Node.js 24+ for development and tests, the Xcode Command Line Tools on macOS, and on Windows the MSVC C++ Build Tools with a Windows SDK.

```
git clone https://github.com/itsfutsy/OmegaStar.git
cd OmegaStar
npm ci
npm run tauri dev
```

`npm run tauri build` makes installers for the platform you're on. On Windows, use PowerShell or cmd rather than Git Bash, or the build fails. `npm run dev` opens the browser preview with an invented office.

Tests:

```
npm test
npm run lint
npm run build

cd src-tauri
cargo test --locked
cargo clippy --all-targets --locked -- -D warnings
cargo build --locked
```

Your office lives in the app data directory: `~/Library/Application Support/OmegaStar` on macOS, `%APPDATA%\OmegaStar` on Windows and `~/.local/share/OmegaStar` on Linux. A dev or dogfood build uses `OmegaStar-dev` or `OmegaStar-dogfood` beside it, so it never touches your real office. Set `OMEGASTAR_DATA_DIR` to use another folder. Errors are logged to `omega.log` there.

</details>

## Support and license

If OmegaStar saves you time, you can [buy me a coffee](https://buymeacoffee.com/futsy). Starring the repository and telling a friend helps too.

Copyright (C) 2026 Abram Industries Pty Ltd. Licensed under the [GNU Affero General Public License v3.0](LICENSE). Commercial licences without the AGPL's terms are available from Abram Industries ([abramindustries.com](https://abramindustries.com)).

<p align="center">
  <sub>Proudly sponsored by <a href="https://vibetyper.com/?utm_source=omegastar&utm_medium=readme&utm_campaign=sponsor"><img src="https://vibetyper.com/images/vibe-typer-logo.png" alt="" width="16" height="16" align="absmiddle"> <strong>Vibe Typer</strong></a></sub>
</p>

[![As seen on Open Source Alternatives](https://www.opensourcealternatives.to/badge-osa.svg)](https://www.opensourcealternatives.to)
