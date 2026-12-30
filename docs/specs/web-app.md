# P40 · Web app

People use herder from a browser with no app installed: the same fleet, sessions, settings
and administration as the Mac app. The browser is an ordinary herder **device**. It holds its
own device key and reaches every machine over the same end-to-end mutual TLS as the apps, so
neither the hub nor anything in between sees inside or gains new authority.

## Decisions

### The browser is a device

- `herder-client-core` compiles to `wasm32-unknown-unknown` and runs in the browser:
  rustls, the device key, the protocol, the cache and the supervisor. The browser's only
  transport is a WebSocket, so the web app reaches a machine through a `wss://` address
  of it or of its hub (a tunnel or a reverse proxy with a web-PKI certificate,
  [public-access.md](../public-access.md)). It runs the same pinned, mutual TLS inside the
  WebSocket's binary frames, as the apps already do through a tunnel. Hub relay
  ([hub-relay.md](../hub-relay.md)) then reaches every other machine.
- The tunnel listener admits WebSocket upgrades whose `Origin` is the web app's
  (`https://herder.sh`) or a loopback `http://` origin (for `trunk serve`), and refuses every
  other origin with 403. That is safe because the inner mutual TLS, with the pinned daemon
  certificate and a device key no other page can reach, still authenticates every connection.
- A machine with no `wss://` address can't be reached from the browser, unless the browser
  runs on a computer whose herder daemon is linked to its hub: then the page reaches the hub
  through that daemon on loopback ([web-local-bridge.md](web-local-bridge.md), proposed).
  Otherwise the web app says so and links to the remote access setup. Browsers can't set custom headers on a
  WebSocket, so a front door such as Cloudflare Access works only through its browser
  cookie, not through service-token headers.
- The device key lives in the browser's IndexedDB for the web app's origin. Each browser
  profile is its own device, listed under its person like any other. An owner can revoke it
  the same way.
- No contract changes are needed to connect: the browser signs in with the existing
  `SignIn` methods. Any client-core API added for the browser goes through its own
  `[CONTRACT]` issue.

### Signing in says where the link comes from (P40.17, #1388)

- Superseded by P46.3 (`docs/specs/add-device.md`): the welcome page is "Sign in to herder"
  with one Sign in, which asks herder on this computer (its bridge's probe, P46.1) which hub
  it is linked to and signs in there with a code another device approves; a sign-in link
  (`https://app.herder.sh/#join=<the herder://fleet link>`) opens into signing in with no
  paste. Pasting a link waits under "Have a link?", for links from older apps, and says where
  one comes from: Hub › Add › A web browser › No herder on that computer?. Hub › Add asks what
  is being added (your iPhone or iPad, a web browser, a computer to run agents) and shows one
  step for each. A link shows when it stops working only when it carries a time: the relay
  token's expiry in the hub's sign-in pass. A link without a time makes no claim about it.
- A browser hears nothing of why a WebSocket failed. A hub that is off and one that refuses
  the upgrade with 403 (hubs before herder v0.32.0 refuse browsers) look the same to it, so
  the error names both, with what to do about each. Past the link's own expiry, failing to
  reach the hub is reported as the link having expired. A refused invite or claim code says
  it is "wrong, expired or used already". The daemon can't tell which, so neither can the app.
- A herder.sh passkey alone, with no link, can't sign a new browser in without a contract
  change. Signing in needs the machine's address and certificate fingerprint before the
  passkey prompt, because the challenge comes from the daemon over TLS that pins that
  fingerprint. A discoverable-credential `get()` with no `allowCredentials` already runs
  when a person pastes an address and fingerprint, but a passkey carries neither of them.
  Doing without a link would need one of these: a herder.sh directory that maps a credential
  to its hub's address and fingerprint, the hub's address and fingerprint stored on the
  credential (`largeBlob`, which browsers support unevenly), or trust on first use of the
  hub's certificate. Each is a protocol or client-core contract change, so the link stays.

### Where it's served: `https://app.herder.sh`

- herder's passkeys belong to the relying party `herder.sh` (`PASSKEY_RP_ID`). A browser can
  use them on `herder.sh` and its subdomains. Serving the app from `app.herder.sh` lets a person
  **sign in, claim a machine and accept an invite with a passkey in the browser alone**.
  That is what "without apps" requires. Synced passkeys (iCloud Keychain, Google Password
  Manager) are the same ones the apps use.
- Decided by the owner on 2026-12-28: the app has its own origin, `https://app.herder.sh`, on
  Cloudflare Pages (`.github/workflows/web.yml`, project `herder-web`), apart from the
  marketing site on GitHub Pages at `herder.sh`. The app keeps device keys in IndexedDB, and a
  page that could open the machines' WebSockets could use them. Before the move it shared
  `https://herder.sh` with the marketing site, so a flaw in any page of the site reached the
  app. Now a machine admits a browser's connection only from `https://app.herder.sh`, both
  through a tunnel and through the local bridge (`ws/tunnel.rs` `WEB_APP_ORIGIN`). It
  verifies a passkey signed on `https://herder.sh` (the apps) or `https://app.herder.sh`
  (the web app), and on no other subdomain (`auth/passkeys.rs`).
- Browsers that signed in at `herder.sh/app/` must sign in again: IndexedDB is per origin.
  `herder.sh/app/` serves the old build until the first release built for `app.herder.sh` is
  out (`pages.yml`). From then on it deletes the profile the app kept on `herder.sh`, whose
  device keys no page there should hold, and redirects to `app.herder.sh`, keeping the link's
  query and fragment.
- A machine on a release from before the move admits only `https://herder.sh`, so the app at
  `app.herder.sh` can't reach it until it is updated. No shim keeps the old origin.
- Cloudflare Pages serves real headers (`_headers`, written by `web.yml`): `frame-ancestors
  'none'`, `nosniff` and no referrer for every file, `index.html` fetched fresh and the
  hashed files cached for good. The Content-Security-Policy stays a `<meta>` tag
  (`scripts/csp.py`), which holds the loader script's hash.
- `app.herder.sh` serves only static files: the WASM bundle and its HTML shell, published from
  each release. It never sees traffic to machines. The browser connects directly to the
  person's machines and hub.
- A hub does not serve the web app in this phase.

### Built in Rust with Leptos

- The UI is a new crate, `herder-web` (Leptos, client-side rendering, built with `trunk`).
  It calls `herder-client-core` directly, as the Linux app does, so a protocol or core
  change that breaks it fails `ci` in the same PR. There is no binding layer and no
  JavaScript toolchain.
- It follows the Apple apps' design ([apple-design.md](../apple-design.md)): light and dark,
  and responsive from phone to desktop. A narrow window folds its panes as the Mac's does.
- `docs/screens.toml` gains a `web` column beside `apple` and `linux`, with the same
  `// screen: <id>` tags and `scripts/screens.py` checks. A screen not yet in the web app is
  `web = { todo = "P40.<n>" }`. AGENTS.md's "Apps" rule covers the web app too once a
  screen is level.

### Full parity, grown in layers

The web app aims for everything the Mac app does. Each layer lands on a web app that works
end to end:

1. Foundation: client-core on WASM, the `herder-web` shell, signing in, publishing to
   `app.herder.sh`, and the `web` column in `screens.toml`.
2. The window and its lists, starting a session, a session (transcript, composer,
   approvals, questions, children, artifacts, checkpoints, pull requests).
3. Terminals, for owners only (xterm.js-equivalent rendering of the existing terminal
   stream). Members never see one.
4. Hub and machines, providers and accounts.
5. People, devices and passkeys, including approving other devices and browsers from the
   web app.
6. Integrations and bots, projects, skills, activity and shortcuts.

### No diagnostics from the browser

The web app sends no diagnostics: `herder-client-core` records none on wasm32 (its Sentry and
PostHog clients do not run in a browser), and the web app adds none. So it never asks whether
to send them: the Diagnostics question is `na` in the `web` column. If the web app ever sends
diagnostics, this decision changes first, and the question comes with it.

### Keyboard shortcuts in the browser

A browser keeps its own shortcuts (Ctrl or ⌘ with a letter, digit or Tab, and some function
keys), and a page can't reliably take them. So the web app's shortcuts are single keys, as
many web apps' are, which act only while no text field has the focus: `N` for a new session,
`R` to reconnect, `?` for the cheat sheet, `,` for Shortcut settings and `1`–`4` for the Board,
Machines, Integrations and Skills. Rebinding refuses a key the browser keeps. The keys are
kept in the browser's `localStorage`, per browser profile, as the apps keep theirs per device.

### Commands that need a passkey

The web client signs a command that needs a fresh passkey assertion (keeping a secret on a
hub, opening a terminal) with the browser's passkey, as the apps sign with Face ID: it opens
`herder-client-core` with the browser's WebAuthn as its `Authenticator`.

Native-only screens (the iPhone tab bar, the pairing QR scanner, nearby-device popups) get
`web = { na = "<why>" }` with a browser equivalent where one exists: a pasted link in
place of a scanned QR code, for example.

### A passkey before risky actions (P40.34)

Decided by the owner on 2026-12-28: in the web app, a risky action needs a passkey used in the
last 15 minutes (`step_up::WINDOW_MS`). Without one, the browser asks first, over a fresh
challenge from the machine the action is for. A cancelled or failed prompt stops the action and
says why. Every passkey signature counts and restarts the 15 minutes, including the ones a
machine asks for itself. The time is kept in memory only, so a reload asks again. Actions
started together wait for one prompt.

- **The machine checks a fresh assertion every time:** approving a device, a browser or a
  terminal's login, approving a request, inviting, changing a person's role or removing them,
  signing a device out, removing a passkey, and keeping, deleting or granting secrets and
  their sets (`CommandBody::sign`, `ApproveLogin`, `ApproveBrowserLogin`, `ApproveAction`).
  The browser prompts for each one, as before.
- **The browser checks, the 15-minute way** (`step_up::risky`): updating a machine's herder,
  signing a provider account in (a machine's account, again or new, a hub login, an API server
  account), moving a machine to its hub's accounts (which removes its own), and deleting a
  provider account, a hub login, a bot, a bot's memory or one of its facts, a scheduled job,
  a skill or a project.

The second list is a check in the browser alone. It stops someone at an unlocked, signed-in
browser, but not someone who has taken this browser's device key out of its storage: the
machine runs those commands for the device's key alone. Having machines require a recent
assertion for them would mean changing herder-protocol, which needs its own `[CONTRACT]` work
item.

### Approving a sign-in

Before the passkey prompt, an approval shows what the daemon recorded of the waiting login
(`inspect_login`, P40.22): what the device calls itself, the address it connects from or that
it is not known, and when it started. The person compares the code with the waiting device, as
before, and is told to approve only a login they just started. The Mac, the iPhone and the TUI
do the same (P40.23). When the lookup fails, there is nothing to approve. A daemon from before
the lookup gives no details: the approval says so and to update herder there.

A hub's `browser_login_request` tells when the browser asked. It has no address: the hub's web
listener is always behind a proxy, and the hub cannot tell whose word an address would be.

### Updating machines (P40.32, #1591)

An owner updates a machine's herder from its page or the Hub's Updates with `update_daemon`,
as the apps do. The newest herder known is the web app's own version, since herder.sh serves
the latest release's build, or a machine's when newer: the browser asks no third party. The
app keeps each update it started past the restart that clears the daemon's stage, so the page
shows it in progress, then reconnecting, then done on the new version, whether the machine is
reached directly or through its hub. Members see the version alone; the daemon refuses them
anyway.

## Done when

- [ ] A person with no app opens `https://app.herder.sh`, signs in with a passkey, and sees
      every machine of their fleet through their hub.
- [ ] A person with only a browser claims a fresh hub, and an invited member joins one.
- [ ] They start a session, follow its transcript live, answer its approvals and questions,
      and open its pull requests, all from a phone-sized and a desktop-sized window.
- [ ] An owner opens a terminal. A member sees no terminal anywhere.
- [ ] Every entry in `docs/screens.toml` has a `web` value that is a tagged item or `na`,
      with no `todo` left.
- [ ] Tests run the web client against daemons and a hub with the fake adapter, with no real
      provider. The WASM build and its tests run in `ci`.

## Implementation rules

One implementation issue per branch and PR. Keep phase codes in issue and PR titles.
Separate public protocol, store and client-core contract changes into their own
`[CONTRACT]` issues. Record changes to these product decisions here before implementing
them.
