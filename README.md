<div align="center">

<img src="assets/icon/herder-rounded.svg" alt="herder" width="128" height="128">

# herder

**Keep every coding agent working, on every machine you own.**

Run Claude Code, Codex, Cursor and OpenCode across all your accounts and machines.<br>
Watch and steer them from a terminal, your Mac, your iPhone, Slack or Telegram.

[![ci](https://github.com/herder-sh/herder/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/herder-sh/herder/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/herder-sh/herder?color=9ece6a&labelColor=1a1b26)](https://github.com/herder-sh/herder/releases/latest)
[![License](https://img.shields.io/github/license/herder-sh/herder?color=9ece6a&labelColor=1a1b26)](LICENSE)
![Platforms](https://img.shields.io/badge/platforms-Linux%20%7C%20macOS%20%7C%20iOS-9ece6a?labelColor=1a1b26)

[Website](https://herder.sh) ·
[Install](#install) ·
[Releases](https://github.com/herder-sh/herder/releases) ·
[iPhone app](https://apps.apple.com/app/id6819734090) ·
[Scripting](crates/herder/README.md) ·
[Hub](deploy/README.md)

<img src="site/img/mac-hero-1440.webp" alt="The herder Mac app showing agent sessions across a fleet of machines" width="900">

</div>

herder runs coding agents (Claude Code, Codex, Cursor and OpenCode) across all your
accounts and Linux machines. It drives each vendor's own unmodified CLI and never touches
provider login tokens. A daemon on each machine hosts agent sessions, fails over between
accounts when one hits its limit, and an optional hub keeps sessions durable. You watch
and steer them from a terminal UI or the native apps for macOS, iOS and Linux, built on a shared
Rust client core.

**Status:** early. Releases ship, but expect rough edges and breaking changes before 1.0.

## Features

- **Never blocked by a usage limit.** When a session hits a limit, herder moves it to the
  next account of that provider with room left, and the agent carries on where it stopped.
- **One fleet, every machine.** Your Mac, Linux boxes and servers in one window: what each
  runs, its load, its accounts and its provider CLIs.
- **Agents that run agents.** A task's agent can start sub-agents, prompt them, wait for them
  and answer their questions, and escalates to you only what it can't decide.
- **Answer from your phone.** Allow, deny or answer an agent from the iPhone app, Slack or
  Telegram, wherever you are.
- **Nothing lost when a machine goes away.** The hub keeps every session, so another machine
  can take a task over. It holds your secrets too, and agents never see them.
- **Share machines, keep your keys.** Invite members to drive sessions; terminals, logins and
  settings stay with the owners. Login tokens stay where the vendor's CLI keeps them.

<p align="center">
  <img src="site/img/tui-session-1600.webp" alt="The herder terminal UI driving an agent session" width="800">
</p>

<p align="center">
  <img src="site/img/ios-board-640.webp" alt="The herder iPhone app: the Board of tasks" width="240">
  <img src="site/img/ios-session-640.webp" alt="The herder iPhone app: an agent session" width="240">
  <img src="site/img/ios-request-640.webp" alt="The herder iPhone app: approving a tool call" width="240">
</p>

[Roadmap and product specs](docs/specs/README.md)

## Install

On Linux (x86_64 or arm64) or an Apple silicon Mac:

```sh
curl -fsSL https://herder.sh/install | sh
herder service install   # run the daemon now and at every boot or login
herder update            # replace herder with the latest release
```

The script installs the binary to `~/.local/bin/herder` after checking its sha256. On Linux
the service is a systemd user service; on macOS it is a launchd LaunchAgent
(`~/Library/LaunchAgents/sh.herder.daemon.plist`) that starts at login and logs to
`~/Library/Logs/herder/daemon.log`.
Set `HERDER_VERSION=1.2.3` to install a specific release.

### The Mac app

There are two builds of the Mac app, with the same bundle id, so either replaces the other and
keeps its data:

- **Download for Mac** on [herder.sh](https://herder.sh) (`herder-app-<version>-macos-arm64.zip`
  in each GitHub Release): signed with Developer ID, notarized, and not sandboxed. It bundles
  `herder`, so **Run agents on this Mac** (Add a machine › This Mac) is one switch: it registers
  the daemon as the app's LaunchAgent (allow it in System Settings › Login Items) and makes you
  its owner with your passkey. It updates itself with Sparkle from `herder.sh/appcast.xml`, on
  launch, daily and from **herder › Check for Updates…**, and an update restarts the daemon on
  the new binary. The daemon's `PATH` is launchd's plus `~/.local/bin`, `~/.cargo/bin` and
  Homebrew's; it logs to `~/Library/Logs/herder/daemon.log`.
- **TestFlight / App Store**: sandboxed, so it runs agents only through
  `herder service install` in Terminal, and updates through the App Store.

Use one or the other on a Mac, not both the switch and `herder service install`.

### From your distro's package manager

herder's own signed package repos install `herder` and the herder app (`herder-gtk`, with its
launcher entry), and your system updater keeps them current. Set the repo up once:

Arch and Omarchy (updates with `sudo pacman -Syu`; on Omarchy, `omarchy update`):

```sh
curl -fsSL https://herder.sh/pkgs/herder.asc | sudo pacman-key --add -
sudo pacman-key --lsign-key E7C0EBCD984AB65B10F775CD775A00BEC60EFF39
printf '\n[herder]\nSigLevel = Required\nServer = https://herder.sh/pkgs/arch/$arch\n' | sudo tee -a /etc/pacman.conf
sudo pacman -Syu herder
```

Debian 13, Ubuntu 24.04 or newer (updates with `sudo apt upgrade`):

```sh
sudo curl -fsSLo /etc/apt/keyrings/herder.asc https://herder.sh/pkgs/herder.asc
echo 'deb [signed-by=/etc/apt/keyrings/herder.asc] https://herder.sh/pkgs/apt stable main' | sudo tee /etc/apt/sources.list.d/herder.list
sudo apt update && sudo apt install herder
```

Fedora 42 or newer (updates with `sudo dnf upgrade`):

```sh
sudo curl -fsSLo /etc/yum.repos.d/herder.repo https://herder.sh/pkgs/rpm/herder.repo
sudo dnf install herder
```

Then run `herder service install` as above. Each upgrade restarts the herder services that run
the packaged `/usr/bin/herder`. The packages are for x86_64 and aarch64; how
they are built and signed is in [linux/packaging/repo](linux/packaging/repo/README.md).

The service keeps the installing shell's `PATH`, so the daemon finds the agent CLIs your shell
does. It runs each CLI's `--version` once, and again only when its binary changes. A version
manager's shim (mise, asdf, proto) on that `PATH` is never run: the daemon asks the manager
which binary it selects, and reports a tool that is not installed as missing rather than let
the shim install it. `herder service install` warns when `PATH` holds such a shim directory.

### Make the machine yours

`herder service install` prints a `herder://own` link and QR code, and `herder claim` prints
them again. Scan the code with the iPhone app, or paste the link into the Mac app's Add to
Fleet, and approve with Face ID: you are the machine's owner, by your passkey.

### Without a Mac or an iPhone

A terminal can be that owner too. `herder claim` also prints the command for it:

```sh
herder claim                       # on the machine
herder login 'herder://own?...'    # there, or on any other machine with herder
herder                             # the terminal UI
```

`herder login` asks for your name and a new passphrase, makes a passkey for herder.sh and
keeps it in `~/.config/herder/passkey.json`. The private key is sealed under the passphrase
(Argon2id, ChaCha20-Poly1305), so a copy of the file is useless without it; nothing else can
unseal it, so do not forget it. If you do, delete the file and run `herder claim` again.

The terminal UI then asks for the passphrase wherever the apps ask for Face ID: opening a
terminal, changing secrets, and these commands, typed after `/` in a prompt or in the
palette (`ctrl+p`):

| Command | What it does |
| --- | --- |
| `/approve <code>` | Signs in another terminal of yours that ran `herder login` and shows that code |
| `/approve`, `/refuse` | Answers what such a terminal, which has no passkey, asks to do |
| `/invite owner\|member` | Copies a `herder://invite` link: someone opens it in the app, or runs `herder login '<link>'` |
| `/people`, `/role <name> owner\|member`, `/remove <name>` | Lists a machine's people, changes a role, removes someone |

The same passkey claims your other machines (`herder claim` there, `herder login '<link>'`
here), and on a machine that already knows you a plain `herder login` signs a terminal in with
it. To add an iPhone or a Mac later, `/invite owner` and open the link in the app: the app
makes its own passkey, so it joins as a second owner next to the terminal's.

### Check the machine

```sh
herder doctor            # or: herder doctor --config /path/to/daemon.toml
```

It checks that the config parses, each provider's CLI runs, each account is logged in, git
and `gh` are set up, the service is installed and running, the daemon answers on its listen
addresses and the hub (if any) is reachable. Each line is ✓ (pass), ! (warning) or ✗
(fail), with how to fix anything that does not pass. It exits non-zero while a check fails, so
run it until it passes.

## Keeping accounts safe

herder logs each account in with the vendor's own CLI, on the machine that runs it, so the
provider sees that machine's network. Providers may flag or suspend subscription accounts
whose traffic looks unusual. To lower the risk:

- Run herder on machines with a residential connection, such as spare PCs at home, rather
  than VPSs or other datacenter addresses.
- Don't log in or run sessions through a VPN or proxy service.
- Don't log the same account in on many machines that work at once. Spread your accounts
  across machines instead.
- Don't use a subscription in third-party tools or proxies alongside herder. herder only
  ever runs it through the vendor's CLI.

herder can't make an account safe from suspension. Check each provider's terms for what
your plan allows.

## Using herder from a phone

Run bare `herder` over SSH or mosh from a phone SSH app. Below 65 columns the TUI shows one
pane at a time, with a bar of buttons for what can be done now over the status line. Every
view works with only these keys:

| Key                  | Does                                                    |
| -------------------- | ------------------------------------------------------- |
| ↑ / ↓                | move the selection, or scroll                           |
| PgUp / PgDn          | page                                                    |
| Home / End           | first / last; End follows the transcript again          |
| Tab / Shift-Tab      | next / previous button of the bar (forms: next field)   |
| Enter                | open, or press the button Tab moved to                  |
| Esc / Backspace      | back, or close a dialog                                 |

So approving a tool call is Tab, Enter. The letter shortcuts (`?` lists them) still work.

**Termius** sends gestures as keys, never as mouse events. In its keyboard settings, map:

- swipe up / down → Up / Down arrow
- two-finger swipe up / down → PgUp / PgDn
- swipe left / right → Shift-Tab / Tab

**Moshi** sends taps and swipes as mouse events once Mouse Mode is on; herder takes them,
so a tap opens a row or presses a button and a swipe scrolls. `:mouse off` hands the mouse
back to the app, to select text.

## Pasting images

In the composer, Ctrl+V attaches the clipboard's image, in any terminal with a local
clipboard. Cmd+V does too where the terminal passes it on when it has no text to paste;
text still pastes as text:

| Terminal (macOS)  | Cmd+V with only an image on the clipboard                                    |
| ----------------- | ---------------------------------------------------------------------------- |
| Ghostty 1.3.1+    | attaches it, with no config: the default `keybind = performable:super+v=paste_from_clipboard` passes Cmd+V on |
| Ghostty ≤ 1.3.0   | sends nothing; update Ghostty, or use Ctrl+V                                 |
| iTerm2 3.7+       | asks; "Save to Temp File and Paste Path" attaches it                         |
| kitty, WezTerm    | sends nothing; use Ctrl+V                                                    |

Over SSH there is no clipboard to read: attach a file with `@path`.

## Selecting text

On a desktop terminal, drag over the transcript to select text; letting go copies it to the
clipboard (OSC 52) and says "copied". Double-click copies a word, triple-click a line, and
`c` in the transcript copies the chosen item, or the last reply. For the terminal's own
selection, Shift-drag (Option-drag in some macOS terminals), or `:mouse off`.

## Build and test

Requires Rust (the toolchain is pinned in `rust-toolchain.toml`).

```sh
cargo build --workspace
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p herder -- --version
```

## Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md) and [AGENTS.md](AGENTS.md) before opening a PR. To
report a security issue, see [SECURITY.md](SECURITY.md).

## License

Apache-2.0. See [LICENSE](LICENSE).
