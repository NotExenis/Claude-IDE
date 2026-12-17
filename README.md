# Sennit

<p align="center">
  <img src="docs/screenshots/editor-chat.png" alt="Sennit: the editor with the AI chat open next to the code, continuing one conversation across two accounts" width="900">
</p>

<p align="center">
  <b>One editor, all your AI subscriptions, one chat history.</b><br>
  No API keys: it runs the official CLIs you already pay for.
</p>

A fast, native code editor with a built-in AI chat, written in Rust. It does not talk to any
AI service itself: it drives the command-line tools you already have (`claude`, `cursor-agent`, `codex`)
as subprocesses, each signed in under your own account. That lets you keep **several
accounts** (for example two Claude subscriptions, a Cursor one and a ChatGPT one) and **one shared chat
history** across all of them, switching explicitly whenever you like.

> **Status: early.** Developed and used daily on Linux. Windows and macOS are being brought
> up (see [Platforms](#platforms)). Expect rough edges and breaking changes.
> The app was called `claude-ide` before; the release files and the data folder still use
> that name.

## What it does

- **Editor**: tree-sitter highlighting for ~17 languages, tabs, find, file tree with a
  right-click menu, project search, command palette, integrated terminal (tabs, search,
  mouse support), an extensive settings page, and keyboard shortcuts you can change there.
- **AI chat**: streaming replies, tool-call cards, diffs and one-click revert of what the
  agent changed, usage meters, retry on another account, and an account switch that replays a
  condensed transcript so the new account has the context. A command allow-list controls what
  the agent may run. MCP servers (command or HTTP) added in Settings are offered to Claude on
  every account.
- **Skills**: a built-in library of short, practical skills (languages, code review, tests,
  debugging...) installed into each account's own config, plus import from a folder or git.
- **Remote work over SSH**: browse and edit files on a server, search it, open a terminal in
  it, and let the AI work on remote folders (via `sshfs`). Uses your system `ssh`, keys and
  `~/.ssh/config`; the app never sees passwords or keys.
- **Extensions**: themes, snippets, code completion and commands, written by anyone as a
  folder (optionally with sandboxed WebAssembly code), checked before installing and limited to
  the permissions you approve. See [docs/EXTENSIONS.md](docs/EXTENSIONS.md).

## Screenshots

<table>
  <tr>
    <td width="50%"><img src="docs/screenshots/accounts.png" alt="Accounts: two Claude accounts, a Cursor account and an OpenAI account, all signed in"></td>
    <td width="50%"><img src="docs/screenshots/skills.png" alt="Skills: bundled skills, enabled per account"></td>
  </tr>
  <tr>
    <td align="center"><b>Accounts</b>: each signs in through its own CLI</td>
    <td align="center"><b>Skills</b>: installed into every account</td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/screenshots/palette.png" alt="The command palette"></td>
    <td width="50%"><img src="docs/screenshots/settings.png" alt="Settings: what the agent may do, and how much history a new account gets"></td>
  </tr>
  <tr>
    <td align="center"><b>Command palette</b></td>
    <td align="center"><b>Settings</b>: you decide what the agent may do</td>
  </tr>
</table>

## Privacy and safety

- The app makes **no network connections of its own** and has no telemetry. Only the CLIs you
  installed (and `ssh`/`git` when you use those features) touch the network. The one exception is
  an **optional update check** (Settings, off by default): one anonymous request to GitHub for
  the latest *release*, through the system `curl`. It only tells you a newer version exists.
  A release is downloaded and installed only when you press "Check for updates" in Settings, and
  only if its signature and checksum verify.
- It never reads, copies or transmits your login tokens: you sign in through each CLI's own
  flow, and each account lives in its own isolated config folder.
- Chat history is stored locally in a SQLite file in your user data folder (not encrypted).
- There is no automatic account rotation. Switching accounts is always your action.
- Extension code runs only in a WebAssembly sandbox: no network, no programs, files only inside
  the folder you have open and only if you approved it. See [SECURITY.md](SECURITY.md).

## Platforms

| | Linux | Windows | macOS |
|---|---|---|---|
| Editor, chat, terminal, skills, extensions | works (developed here) | type-checks; **not yet run** | core crates compile; UI not yet built |
| Claude CLI | yes | yes (native installer) | yes |
| Cursor CLI | yes | **no** (Cursor ships no Windows CLI) | yes |
| OpenAI Codex CLI (ChatGPT sign-in) | yes (**not yet tried with a real account**) | OpenAI calls native Windows experimental | yes |
| SSH remote (files, search, terminal) | yes | yes, **key/agent logins only** (OpenSSH for Windows cannot share a connection) | yes |
| AI on remote folders (`sshfs`) | yes | no | needs macFUSE (untested) |

Windows is the next focus. If you try it, bug reports with details are very welcome.

## Install

Download from the [Releases](https://github.com/NotExenis/Sennit/releases) page (verify the
file against `SHA256SUMS`; releases also carry GitHub build-provenance attestations):

- **Linux**: `claude-ide-<version>-x86_64.AppImage`. `chmod +x` it and run it. For the icon in
  your taskbar, run it once from the AppImage menu entry of your launcher or use
  `packaging/linux/install-desktop.sh`. Delta updates are available with
  [AppImageUpdate](https://github.com/AppImage/AppImageUpdate) if you want them; nothing updates
  by itself.
- **Windows**: `claude-ide-<version>-windows-x64-setup.exe` (installs for your user, no
  administrator rights). The builds are **not code-signed yet**, so
  Windows SmartScreen will warn ("unrecognized app"): choose *More info* -> *Run anyway*, or build from
  source.

### Updates

Updates are **never automatic**, and the app never follows a branch or commit. Releases are tagged
and published by the maintainers; you choose when to install one. Settings -> About has a
"Check for updates" button, and Settings -> General can check once at startup (off by default).
Checking only reports that a newer release exists.

If one exists, **Update now** downloads it, but installs it only if the release's `SHA256SUMS` carry
a valid signature from the project's release key (built into the app) and the download matches its
checksum; otherwise it is discarded and your installed copy is untouched. It works for the AppImage
(replaced in place, then "Restart now") and on Windows (runs the verified installer). Other installs
get a link to the release page. Details and the maintainer setup: [docs/RELEASING.md](docs/RELEASING.md).

## Build and run

You need [rustup](https://rustup.rs). The repository pins a nightly toolchain in
`rust-toolchain.toml` (gpui needs nightly); rustup installs it on first use.

```sh
cargo run -p ui                      # debug build
cargo build --release -p ui          # optimized, ~58 MB
cargo test --workspace
```

**Linux**: a Vulkan-capable GPU and driver, and the usual build packages, e.g. on
Debian/Ubuntu: `build-essential pkg-config clang libxkbcommon-dev libxkbcommon-x11-dev
libwayland-dev libx11-xcb-dev libxcb1-dev libfontconfig1-dev libvulkan-dev`. Wayland or X11.

**Windows**: Visual Studio Build Tools (MSVC) with the Windows SDK, and Git for Windows.
Optional: the OpenSSH client (Windows feature) for remote work.

**macOS**: Xcode command line tools (Metal is used for rendering).

Optional runtime tools: the `claude` CLI, `cursor-agent`, `codex` (`npm install -g @openai/codex`), `git` (skill and extension import),
`ssh`, and `sshfs` (AI on remote folders; Linux/macOS).

## Layout

```
crates/
  ui/          the application (gpui)
  agents/      Claude, Cursor and Codex CLI adapters, provider-neutral event stream
  store/       SQLite: accounts, chats, settings
  skills/      skill parsing, bundled skills, import, per-account sync
  terminal/    shell in a PTY + VT emulation
  remote/      SSH hosts, remote file operations, sshfs mounts
  extensions/  extension packages, install-time checks, WebAssembly sandbox
extensions-sdk/   SDK and example for writing extensions
docs/             architecture, roadmap, extension guide
```

More in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md). Contributing: [CONTRIBUTING.md](CONTRIBUTING.md).

## License

Licensed under either of [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE) at your option.
Third-party notices are in [NOTICE](NOTICE). Not affiliated with Anthropic, Cursor or OpenAI.
