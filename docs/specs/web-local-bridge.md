# P40.31 · The web app through herder on the same computer

Status: **proposed**, waiting for the owner. This is a security design, so nothing here is
built until the owner answers the open questions below.

A browser can't sign in to a hub that is reachable only on the home network or over a VPN.
The web app at `https://herder.sh/app/` can open only a WebSocket, and over https only to a
`wss://` address with a web-PKI certificate. A hub at `172.20.40.200:7447` with herder's own
self-signed, pinned certificate offers neither. Today the fix is to expose the hub through a
tunnel or a reverse proxy ([public-access.md](../public-access.md)). Some owners won't expose
their hub to the internet at all.

This spec covers the case where the browser runs on a computer that also runs a herder daemon
linked to that hub: the Mac app's bundled daemon, or `herder daemon` on Linux. The page talks
to that daemon on loopback, and the daemon forwards the bytes to the hub. The hub stays off
the internet.

Parent spec: [web-app.md](web-app.md) (P40, #1296).

## Open questions for the owner

Decided: Safari (1) and one-tap sign-in ([below](#one-tap-sign-in-from-the-herder-app-on-the-same-computer)).
Still open: 2 to 5.

1. ~~Safari~~ **Decided 2026-12-28:** Chrome, Edge and Firefox only. Safari shows "Open this
   page in Chrome or Firefox, or use the herder app." See [Safari](#safari-decided-chrome-edge-and-firefox-only).
2. **On by default?** Any process on the computer, including other OS accounts and sandboxed
   apps, can reach the bridge. What it gets is ciphertext to the hub's sign-in surface, through
   the daemon's routes, including herder's WireGuard on the hub (see
   [threat T4](#threats)). **Recommended: on by default** for `herder daemon` and the Mac app's
   daemon, with `bridge = "off"` in `daemon.toml`, once the hub change in question 5 has
   landed. The alternative is off by default, which
   means each owner turns it on before the web app can use it.
3. **A bridge key?** Optional hardening for T4. A herder app on the computer opens the web app
   with a one-time key in the URL fragment. The page keeps the key and sends it in
   `Sec-WebSocket-Protocol`, the one header a page can set on a WebSocket. Only a page with
   the key gets through. That shrinks T4 from "any local account" to "the person who opened
   the link", at the cost of one more step per browser. **Recommended: not in the first
   layer.** T4 gains a knock on the hub's door, not a way in. Revisit if owners run multi-user
   machines.
4. **The daemon itself as a target.** The bridge could also forward to the daemon on the same
   computer, so a browser there reaches its own machine with no hub. That's cheap, and it
   works on a machine that isn't linked to any hub. **Recommended: yes.**
5. **A hub change to keep room for the host's own link.** Today a host's link to its hub takes
   a pass from the hub's direct gate, the same gate a bridged stream from that computer takes.
   That gate allows 32 unauthenticated connections per peer address and 64 in all. A
   stranger's connection parked in a login holds its pass for up to 10 minutes. The bridge's
   own cap (16 streams to the hub) keeps a local flood from filling the per-peer gate. It
   doesn't stop the flood taking half of it, or a quarter of the hub's whole gate.
   **Recommended:** a separate hub item that caps pending logins per peer address, so a parked
   login stops holding a gate pass. Land it before the bridge is on by default.

## Browser facts (checked 2026-12-28)

| Browser | `ws://127.0.0.1` from an https page | Gate |
| --- | --- | --- |
| Chrome, Edge (Chromium 147+) | Allowed: loopback isn't mixed content | `loopback-network` permission, asked once per origin |
| Chrome 142–146 | Allowed | WebSockets weren't gated by Local Network Access yet |
| Firefox 153+ | Allowed | `loopback-network` permission, same prompt |
| Firefox before 153 | Allowed | None |
| Safari, every WebKit browser | **Blocked as mixed content** | Local Network Access only behind a flag |

- Mixed Content treats `127.0.0.1`, `[::1]` and `localhost` as potentially trustworthy, so
  Chromium and Firefox let an https page open `ws://` to them. Chrome's guidance says so for
  WebSockets explicitly. It also says a WebSocket takes no `targetAddressSpace` option (passing
  one throws `SyntaxError`). Use a loopback IP literal or `localhost`; any other name needs
  `wss://`.
  [Chrome: Local Network Access](https://developer.chrome.com/docs/modern-web-guidance/guides/security/local-network-access),
  [MDN: Mixed content](https://developer.mozilla.org/en-US/docs/Web/Security/Defenses/Mixed_content).
- Chrome 142 introduced the Local Network Access prompt. Chrome 145 split it into
  `local-network` and `loopback-network`. Chrome 147 extended it to WebSockets and
  WebTransport. The prompt reads "*&lt;origin&gt;* wants to access other apps and services on this
  device". The grant belongs to the origin, here `https://herder.sh`, not to one port. Chrome's
  guidance:
  - Read the state with `navigator.permissions.query({name: 'loopback-network'})`, in
    `try`/`catch`, treating a name the browser doesn't know as `prompt`.
  - Never query the legacy `local-network-access` name, which crashes older renderers.
  - Never fire a gated request on page load; fire it from a click.
  - Permissions are denied automatically in insecure contexts.
  [Chrome: Local Network Access](https://developer.chrome.com/docs/modern-web-guidance/guides/security/local-network-access),
  [MDN: Local network access](https://developer.mozilla.org/en-US/docs/Web/Security/Defenses/Local_network_access).
- Firefox 153 (July 2026) supports `local-network` and `loopback-network`, with the same
  prompt. It never added the `local-network-access` alias. Administrators can preset the
  behavior with the `LocalNetworkAccess` policy.
  [Firefox policy](https://firefox-admin-docs.mozilla.org/reference/policies/localnetworkaccess/),
  [browser-compat-data #30685](https://github.com/mdn/browser-compat-data/pull/30685).
- Safari still blocks `ws://` and `http://` to `localhost` and `127.0.0.1` from https pages.
  WebKit bug 171934 ("don't treat loopback as mixed content") is still NEW. Apple's position
  in that thread is that the exemption should ship only together with Local Network Access.
  WebKit's Local Network Access work (PR 72974) sits behind a flag that is off by default.
  Safari does treat a top-level `http://localhost` page as a secure context (WebKit bug
  232088), though bug 281149, "WebKit is inconsistent about whether localhost is a secure
  origin", was reopened.
  [WebKit 171934](https://bugs.webkit.org/show_bug.cgi?id=171934),
  [WebKit 232088](https://bugs.webkit.org/show_bug.cgi?id=232088),
  [WebKit 281149](https://bugs.webkit.org/show_bug.cgi?id=281149).
- iPhone and iPad browsers are all WebKit, and run no herder daemon either. The bridge never
  applies there.

The brief's facts held. The one update: Firefox gates loopback behind the same permission
since 153, so the permission check applies to Firefox as well as Chrome.

## What exists

- **The tunnel listener** (`crates/herder-daemon/src/ws/tunnel.rs`) takes WebSocket upgrades
  on loopback and runs the client's ordinary connection inside their binary frames. That
  connection is TLS with the pinned daemon certificate and the device certificate, then the
  WebSocket and the hello. The listener admits an `Origin` of `https://herder.sh`
  (`WEB_APP_ORIGIN`) or a loopback `http://` origin (for `trunk serve`), and refuses any other
  origin with 403. It also applies:
  - a `Gate` on connections that haven't signed in yet: 64 in all, 8 per client address;
  - `UNAUTHENTICATED_BYTES` (256 KiB) of reads before signing in;
  - frames of at most 256 KiB.
- **The gateway** (`crates/herder-daemon/src/ws/gateway.rs`, `RelayRoute::Gateway`) is the
  native apps' version of this idea. An app or the TUI on the same machine asks its daemon for
  a stream to an address. The daemon dials it by its own routes and copies ciphertext. Only a
  loopback client that shows the 0600 key from `gateway.json` gets in, and only to a machine
  in its profile or to the hub. A browser can't read that file, so the gateway itself can't
  serve the web app.
- **The hub link** (`crates/herder-daemon/src/hub/{link,client,route}.rs`) dials the hub from
  `[hub] address`, pinned to `[hub] fingerprint`. When that address doesn't answer within
  5 s, it falls back to herder's WireGuard on the hub (the host's own enrollment in
  `hub-wireguard.json`). After that, it tries a WireGuard config imported on the machine
  whose `AllowedIPs` cover the hub. `HubRoute` remembers when the hub's address last failed,
  so it tries the tunnel first for 5 minutes.
- **Client-core in the browser** already accepts `ws://` tunnel URLs
  (`address::normalize_url` keeps the path) and opens them with the browser's WebSocket
  (`tunnel::open` on wasm32). Inside, it runs the pinned TLS. `FleetMachine::hosts` (sign-in
  from a link) and `Client::set_addresses` (saved machines) are public. A `hub://<id>` address
  reaches a machine through its hub, using the hub's saved addresses.

## Decisions

### The bridge listener

- `herder daemon` (and the Mac app's bundled daemon) listens on **`127.0.0.1:7450`** for the
  bridge. A hub (`herder hub`) runs none: no browser runs where a hub runs.
- **Why a fixed port.** A page can't discover a port. It can't read a file on the computer,
  can't use mDNS, and scanning ports would mean one permission-gated request per guess. So
  the web app knows one port. 7450 is the first one herder doesn't already use: 7447 is the
  daemon's listener, 7448 the tunnel listener's default and a hub's listener, and 7449 appears in the tunnel examples
  in `deploy/README.md` and the hub's Cloudflare messages.
- **`daemon.toml`:** `bridge = "127.0.0.1:7450"` is the default. `bridge = "off"` turns it
  off. Any other value must be a loopback address, or the daemon refuses to start, as with
  `tunnel`. A moved bridge works, but the web app won't find it: moving it is meant for a
  port clash. If the port is taken (another daemon on the same computer, or another program),
  the daemon logs a warning and runs without a bridge; that isn't fatal.
- Only `127.0.0.1` is bound, and the web app always dials the literal `127.0.0.1`, never
  `localhost`. That avoids name resolution and the IPv6-first race.
- **What it admits.** A request is refused, with no upstream dial, unless all of these hold:
  - It's a WebSocket upgrade (`GET` with `Upgrade: websocket`). Anything else gets 400.
  - The `Host` is exactly `127.0.0.1:<port>` or `localhost:<port>`, the port being the one
    the bridge listens on. Otherwise 403.
  - Its `Origin` is exactly `https://herder.sh`. Otherwise 403. A request with no `Origin`
    is refused too: native clients use the gateway, not the bridge.
  - Unlike the tunnel listener, the bridge doesn't admit loopback `http://` origins in a
    release build. Any local dev server, notebook or preview tool serves pages on such an
    origin. A remote attacker who gets script into one of them (an XSS, say) would then have
    T4's reach without running a local process. A loopback page reaching loopback raises no
    Local Network Access prompt either. Debug builds also admit loopback origins, for
    `trunk serve`.
  - The path is `/bridge/<fingerprint>`, and the fingerprint (lowercase hex SHA-256) is
    either the linked hub's `[hub] fingerprint` or, if the owner agrees (open question 4),
    this daemon's own certificate's. Otherwise 404, with no body.
  - The caps below have room. Otherwise 429.
- **Naming the target by fingerprint.** The browser already holds the fingerprint, because it
  pins it. That's true for a pasted link and for every saved machine. The daemon holds the
  hub's fingerprint in `[hub]` and its own in its certificate, so the match needs no new
  state. The fingerprint isn't secret. It's in every link.
  - It's also the right identity: the browser will refuse any TLS peer except the one it
    named, so the daemon can't be talked into dialing a machine the browser doesn't mean to
    reach.
  - Nothing in the request is ever dialed as an address. The daemon dials only addresses it
    holds itself, so the bridge isn't an open proxy.

### It forwards ciphertext only

- After `101 Switching Protocols`, the connection carries binary frames only. The bridge
  copies their bytes to the upstream stream and back, as the gateway does. A text frame ends
  the stream. Either side closing ends both.
- Inside, the browser runs its ordinary connection to the hub, end to end: TLS 1.3 pinning the
  hub's certificate, the browser's own device certificate (its key stays in IndexedDB for
  `herder.sh`), then the WebSocket, the hello and the sign-in. Signing in uses the browser's
  passkey, its login code or its pairing, exactly as through a tunnel.
- The daemon never terminates that TLS. It holds neither end's key, presents no certificate
  of its own to the hub, and can't read or alter the traffic. A daemon that tried to answer
  for the hub would fail the browser's pin.
- Relayed machines work unchanged. A machine saved with `hub://<hub id>` is reached through
  the hub's saved addresses, which now include the bridge URL. Each relayed machine is one
  more bridged connection to the hub, with the hub's `/machines/<host>` path inside the hub's
  TLS, where the daemon can't see it.

### How it dials

- **To the hub:** by the same routes and in the same order as the hub link, stopping before
  TLS. That means `[hub] address`, then herder's WireGuard on the hub, then an imported
  WireGuard config, using `HubRoute`'s memory of which one worked. So a laptop away from home
  bridges the browser through the same WireGuard its own link uses. If `[hub] address` is a
  `wss://` tunnel URL, the bridge opens that tunnel's outer WebSocket and copies into it.
  (Someone with such an address will normally reach the hub without the bridge anyway.) The
  bridge dials whenever `[hub]` exists, even with backup and secrets both off, because it's
  only a route.
- **To this daemon:** no socket. The stream takes the tunnel listener's path into `serve`,
  which serves no `RelayRoute::Gateway` upgrade (`ws/conn.rs`).
  - It never takes the direct path. There a loopback peer passes the gateway's first check, and
    only the 0600 key would stand between a browser and the gateway.
  - It gets a gate of its own (see Limits), and `UNAUTHENTICATED_BYTES`.
  - Its login origin is the existing `Direct` route with the loopback address, so `LoginRoute`
    in `herder-protocol` gains no variant.
- Dials get the gateway's 10 s timeout. A failed dial ends the upgrade with the gateway's
  `RelayError` (`unreachable`). The browser can't read the status, so it's for the logs and
  for the tests.

### Limits

The brief proposed applying the tunnel listener's `Gate` and byte cap to the hub-bound
streams. That isn't possible: the daemon sees only ciphertext, so it can't tell when the
inner connection has signed in. The hub applies its own gate and `UNAUTHENTICATED_BYTES` to
the inner connection, as it does to every connection. The bridge adds limits of its own:

- At most **16 open streams to the hub**, whatever their age.
  - A browser holds one stream to the hub and one for each relayed machine. So through the
    bridge, a browser reaches at most 15 machines behind the hub at once.
  - A cap on young streams wouldn't hold, because a stranger's inner connection stays
    unauthenticated on the hub far longer than 10 s:
    - 10 s each for TLS, the upgrade and the hello (`hub/conn.rs`);
    - then 60 s for a passkey challenge;
    - up to 10 minutes parked at a login, waiting for approval (`ws/conn.rs`, `auth/mod.rs`).
  - All that time, the connection holds a pass from the hub's direct gate. The host's own link
    takes passes from the same gate (`hub/conn.rs`, `open`), and over herder's WireGuard it
    shares the peer address too.
  - At 16, a local flood can't fill the hub's 32 per peer, so the host's link and its relay
    streams keep room. It can still take a quarter of the hub's 64 in all. Open question 5
    asks for the hub change that fixes this.
- At most **8 unauthenticated streams to this daemon**, behind a gate of their own. They don't
  share the tunnel listener's gate, so a local flood can't starve the clients Cloudflare
  delivers.
- The upgrade request has 5 s to arrive, with headers of at most 8 KiB. The tunnel listener
  has neither limit (it relies on the 10 s handshake timeout), so these are new code with
  their own tests. Frames, and messages, are at most 256 KiB, as on the tunnel listener.
- Each stream is logged when it opens and ends: origin, target fingerprint, route used, bytes
  each way. Contents are never logged.

### The web app

- **When it tries the bridge.** Only for a machine with no `wss://` address. That's the
  pasted link's case in P40.30 (#1576), and a saved machine that never had one. A machine with
  a `wss://` address never triggers the permission prompt.
- **On Sign in**, never on page load, for each such machine (in practice, the hub), the web
  app:
  1. Queries `loopback-network` in `try`/`catch`.
  2. If the state is `denied`, it doesn't try. It says "Your browser blocks this page from
     reaching herder on this computer. Allow access to apps on this device in this site's
     settings, then try again."
  3. If the state is `granted` or `prompt`, or the query throws because the browser doesn't
     know the name (Chrome before 145, Firefox before 153, Safari), it first constructs a
     `WebSocket` to `ws://127.0.0.1:7450/bridge/` itself. With no target, the bridge refuses
     it without a dial. Safari throws a `SecurityError` from the constructor; that is how the
     web app recognizes Safari, rather than by user agent. Verify this at implementation. In
     the `prompt` state, this probe is what raises Chrome's or Firefox's prompt, and it
     happens inside the click.
  4. Unless the probe threw, it adds `ws://127.0.0.1:7450/bridge/<fingerprint>` to the
     machine's `FleetMachine::hosts`, ahead of any other tunnel URL, and signs in as today.
- **Later page loads.** The bridge URL is saved with the machine, like any address the person
  added. Links shared to other devices leave loopback addresses out (`lib.rs`, `address.rs`),
  so the URL never spreads to them.
  - The web app can't strip the URL before it's dialed. Opening the client starts every saved
    machine at once (`Client::open_with_passkey`), and `set_addresses` needs a client that is
    already open. So the client would reach for loopback on page load. Machines saved as
    `hub://` would too, through the hub's addresses.
  - Client-core therefore needs a way to open with loopback addresses held back. That is a
    client-core public API change (see Contracts).
  - The web app reads the permission before it opens the client. If it's `granted`, the web
    app opens the client with loopback allowed. Otherwise it holds loopback back and shows
    "Connect to herder on this computer" on the machine. A click runs the steps above, then
    allows loopback.
- **When nothing reaches the hub.** The web app says "Open this page on a computer running
  herder, or set up remote access.", linking to remote access setup. In Safari it shows
  instead "Open this page in Chrome or Firefox, or use the herder app." The words are
  coordinated with P40.30 (#1576), which owns the
  no-`wss://` message. The bridge PR extends that message rather than adding another.
- No native app screen changes: the native apps use the gateway. The web app's welcome screen
  changes only its messages, so `docs/screens.toml` gains no entry.

### One-tap sign-in from the herder app on the same computer

Decided by the owner on 2026-12-28. A browser that reached the hub through this computer's bridge
can be approved in the herder app on the same computer with one tap (and the passkey prompt
every approval already needs), instead of the person typing its code.

**Which flow it's built on.** The web app is a herder device, so without a passkey it signs in
as a terminal does:
- the browser calls `start_login` and `reveal_login`, and shows a code made by `login_code`;
- a person's app looks the code up with `inspect_login` (P40.22), which answers
  `waiting_login`;
- the app approves with `approve_login`, signed by the approver's passkey.

The approval sheets of P40.23 already show `waiting_login`. `inspect_browser_login` and
`approve_browser_login` are a different flow: the hub's web hostname, which signs a browser in
with a cookie rather than as a device. One-tap leaves that flow alone, but its sheet shows the
same "which browser, from where" details.

**What changes for the person.**

1. In the browser, they press Sign in with no passkey on this browser. The web app shows the
   code as it does today. If the connection went through the bridge, it also offers **Approve
   in the herder app**, which opens the existing `herder://login?host=…&fp=…&code=…` link.
   Chrome asks once whether to open herder.
2. The link opens the herder app on this computer at the approval sheet it already has for
   `herder://login` links. That's `Approval.swift` and `ApprovalSheet.swift` on the Mac, the
   approval sheet on Linux (whose desktop file handles `herder://`), and `approve.rs` in the
   web app. The sheet runs `inspect_login` as it does today.
3. The app also asks the daemon on its own computer whether that waiting device came through
   its bridge (see below). If it did, the sheet's headline is "A browser on this computer
   wants to sign in as you". It shows the page's origin (`https://herder.sh`), what the device
   calls itself and when it asked, and "Check that the browser shows K7Q-4PD". One button,
   Approve, takes the passkey prompt as every approval does, then sends `approve_login` with
   the code from the link.
4. If it didn't come through the bridge, or the app can't tell, the sheet is the ordinary one,
   unchanged: the address and route, and "approve only a login you just started".

The TUI has no link handler, so its approval still takes the typed code. Once the code is
typed, it shows the same "on this computer" line when the check passes.

**What tells "came through my own bridge" apart from a remote browser.** Two facts, each from
the only party that can know it:
- **The hub vouches for the device.** `waiting_login` gains the waiting device's certificate
  fingerprint, `device`. The device proved it holds that key in its TLS handshake with the
  hub. Nothing on the path can change it, the bridge included.
- **The local daemon vouches for the loopback connection.** When the browser opens a bridge
  URL, client-core appends that machine's device fingerprint: `/bridge/<hub fp>?device=<device
  fp>`. The bridge keeps, for each open stream to the hub, the `Origin` and the device
  fingerprint it was given, until 10 minutes after the stream ends.
- A new local command, `inspect_bridge { hub, device }`, answers whether such a stream existed
  (`bridge_stream { origin, opened_at }`) or `not_found`. Any person signed in to that daemon
  may call it. It reveals only what that computer's own loopback saw.

The sheet says "on this computer" only when both agree: the hub's `device` for that code
matches a bridge record for that hub.

**Why another page or process can't fake it, and what the bridge may honestly vouch for.**

- **The bridge can't see inside.** The inner TLS is end to end, so the bridge can't tell
  which device, person or login is inside a stream, and it doesn't claim to. It vouches only
  for what it saw: a loopback connection whose `Origin` was this, which said it is device
  `D`, bound for this hub. The hub supplies the half the bridge can't see: device `D` is the
  one waiting with this code.
- **A remote browser or attacker** can't make a record in my daemon. It would need to open a
  loopback connection on my computer with `Origin: https://herder.sh`.
  - Pages from other origins are refused (403), and browsers set `Origin` themselves.
  - The herder.sh web app in my browser only ever names its own device key.
  - Sending me an attacker's `herder://login` link (link phishing) therefore gets the ordinary
    sheet, not the "on this computer" one. The attacker's device has no bridge record here.
  - Naming *my* browser's fingerprint in their own login doesn't work either: the hub only
    reports a device that proved its key.
- **Another process on this computer** (T3, T4) can open the bridge with any `Origin`, name its
  own device, start its own login and open a `herder://login` link. The record is honest about
  what that is: something on this computer, not "the browser in front of you". So the sheet
  keeps the code for the person to compare. "Check that the browser shows K7Q-4PD" is the
  check typing used to do. The headline says "on this computer", never "your browser".
- **No password-free path.** The approver's passkey assertion is required, as today, so no
  existing rule is weakened:
  - The code must still be one the hub is waiting with.
  - `inspect_login` keeps its limit of ten wrong codes in ten minutes.
  - The request still expires after ten minutes.
  - The approved device is still listed under the approver.
- **Through herder's WireGuard or a NAT** (a Kubernetes LoadBalancer that rewrites source
  addresses, say), the hub can't match the browser by address. That's why the match is by
  device key and not by socket.
- **The browser keeps its own identity.** It gets its own device key, held in its IndexedDB,
  and uses its own passkey where it has one. The approval only replaces typing the code.
  Commands that need a fresh passkey assertion still need one in the browser.

### Contracts

- **`herder-protocol`: one small, additive `[CONTRACT]` item.** The bridge's port (7450) and
  path (`/bridge/<fingerprint>`) are shared between `herder-daemon` and `herder-web`. Like
  `RelayRoute`'s paths, they're wire contract, so they belong in `herder-protocol`'s `relay`
  module, beside `RelayRoute`. It isn't a `RelayRoute` variant: it's served on its own
  listener, never on a connection to the hub. No `PROTOCOL_VERSION` or `REPLICATION_VERSION`
  change. A daemon from before simply isn't listening, and the web app falls back as it does
  when no daemon runs.
- **`herder-protocol`, for one-tap sign-in: additive, in the same `[CONTRACT]` item.**
  - `waiting_login` gains `device`, the waiting device's certificate fingerprint, with
    `#[serde(default)]`. An older hub leaves it out, and the app shows the ordinary sheet.
  - The bridge path takes `?device=<fingerprint>`.
  - A new command, `inspect_bridge`, is answered with `bridge_stream` or `not_found`. An
    older daemon answers it as an unknown command, and the app shows the ordinary sheet.
  - No version bump.
- **Store schema:** no change. Bridge records live in memory only.
- **Adapter trait:** no change.
- **`herder-client-core` public API: one additive `[CONTRACT]` item**, which also adds
  the call the approval sheets make for `inspect_bridge`, and its `herder-ffi` binding for the
  apps. Appending `?device=` when the client opens a bridge URL is internal to client-core.
  - It adds a way to open the client with loopback addresses held back, and to allow them
    later from a click.
  - Signing in needs nothing new. It uses `FleetMachine::hosts` and the existing `ws://`
    tunnel URLs.
  - A bridge URL sorts as a tunnel, after the LAN addresses. That order is harmless, because a
    browser can't dial LAN addresses anyway.
  - The brief expected no client-core change. The review found that page load needs one.
- **`daemon.toml`** gains `bridge`. Configuration isn't a listed contract.

## Threats

| # | Who | What they could try | What stops it |
| --- | --- | --- | --- |
| T1 | Another website | Open the bridge from its page (cross-site WebSocket hijacking) | `Origin` must be exactly `https://herder.sh` (403). Loopback origins are admitted only in debug builds, so a local web page, or an XSS in one, can't use the bridge. In Chrome and Firefox, the loopback permission is per origin too. |
| T2 | A website using DNS rebinding | Make its name resolve to 127.0.0.1 | Its `Origin` is still its own (403). `Host` must be exactly `127.0.0.1:<port>` or `localhost:<port>`. |
| T3 | A process of the same OS user | Use the bridge directly, forging `Origin` | It gains nothing: it can already read that user's herder device keys, the gateway key and the WireGuard keys. |
| T4 | Another OS account, a sandboxed app with network access, a container on the host network | Use the bridge, forging `Origin` | It gets a ciphertext pipe to the hub's sign-in surface, **through the daemon's routes, including herder's WireGuard enrollment it otherwise lacks**. Past that it needs what any stranger needs: a paired device key, a passkey, a fresh invite, a claim code, or a login a person approves. A login code is bound to both certificates, and the approver has to type it (`ws/conn.rs`). The hub's gate, byte cap and code limits apply as to any stranger. The bridge's cap of 16 keeps the host's link from being locked out. **Residuals:** (a) The hub's knock surface widens from "on the LAN or VPN" to "any account on a computer whose daemon is linked". (b) A login request sent over `[hub] address` shows the approver this computer's own LAN address as `Direct`, which makes it look more trustworthy. Over herder's WireGuard it shows `Hub`, with no address. (c) While an owner has a `herder claim` window open, 5 wrong codes close it (`auth/mod.rs`, `CLAIM_ATTEMPTS`), so a local account can keep the owner from claiming. (d) It can hold 16 of the hub's 64 unauthenticated passes (open question 5). (e) It can probe the hub's pre-auth parsing. These weigh toward off by default on computers with more than one account: open questions 2, 3 and 5. |
| T5 | A process squatting on port 7450 (no daemon running, or it bound first, possibly on purpose and for good) | Pose as the bridge | The daemon only logs that the port was taken and runs without a bridge. Nothing tells the person, and the web app can't tell a squatter from a daemon. With a bridge key (open question 3), a squatter would receive the key and could replay it, which gets it no more than T4. Otherwise it gets ciphertext. It can't pass the hub's pin or read a passkey challenge: the challenge comes from the hub inside the pinned TLS, and the assertion is for `herder.sh`. A login code is bound to its connection (`login_code`). It can deny service and see timing, sizes and the target fingerprint. |
| T6 | A compromised daemon on the browser's computer | Read or change the traffic | It can't, because the TLS is end to end. It can drop or delay traffic and see metadata, like any network on the path. |
| T7 | Anyone | Use the bridge as an open proxy | It dials only the linked hub or itself, at addresses it holds. Nothing in the request is dialed. |
| T8 | Anyone local | Exhaust the daemon or the hub | Each bridge allows at most 16 streams to the hub, and 8 unauthenticated streams to this daemon behind a gate of their own. An upgrade request gets 5 s and 8 KiB, and frames are at most 256 KiB. **Residual:** each computer with a bridge can still take up to 16 of the hub's 64 unauthenticated passes (open question 5). |
| T10 | Anyone who gets a person to open a `herder://login` link for a login of theirs | Get one-tap approval | The ordinary sheet shows unless the local daemon holds a bridge record for the very device the hub says is waiting. A remote device has none. A local one does, and is labelled "on this computer", with the code to compare and the approver's passkey required (see [One-tap sign-in](#one-tap-sign-in-from-the-herder-app-on-the-same-computer)). |
| T9 | `herder.sh`, if compromised | Abuse the loopback grant | That's already a full compromise of the web app, which holds device keys in IndexedDB. **New:** the loopback grant covers every service on the computer's loopback, not only herder's bridge. The marketing site shares the origin, as [web-app.md](web-app.md) notes. This argues for moving the app to its own origin later; it doesn't block this design. |

The brief missed four things:

1. The gateway's 0600 key exists to stop T4, and a browser can't hold it.
2. The daemon can't apply `UNAUTHENTICATED_BYTES` to hub-bound ciphertext.
3. A local flood could lock the host's own link out of the hub.
4. The browser's permission grant covers more than the bridge.

An independent security review of a first draft found more:

- A cap on young streams didn't protect the host's link, because a parked login stays
  unauthenticated for minutes. The fix is a flat cap of 16, plus open question 5.
- Saved machines dial on page load, so client-core needs an option to hold loopback back.
- Any local web page, and any XSS in one, could use the bridge. The bridge now admits only
  `https://herder.sh`.
- A local account can close an open claim window.
- A stream to this daemon must not take the direct path, where only the 0600 key would stand
  between it and the gateway. It also needs a gate apart from the tunnel listener's.
- The upgrade limits are new code, not reuse.

The design above answers each of them, or names it as a residual risk.

## Safari (decided: Chrome, Edge and Firefox only)

The owner chose this on 2026-12-28. Chrome, Edge and Firefox use the bridge. Safari shows "Open
this page in Chrome or Firefox, or use the herder app." The bridge needs a herder daemon on the
same computer, and on a Mac that's almost always the Mac app's, so a Safari user there has the
app already. iPhone and iPad run no daemon. When WebKit ships Local Network Access with the
loopback exemption (bug 171934, PR 72974), Safari works with no change on herder's side beyond
dropping the message.

Considered and rejected:

- **The daemon serves the web app at `http://localhost:7450/app/`.** Safari would allow it,
  because a top-level localhost page isn't mixed content.
  - herder.sh passkeys can't work on a localhost origin, so passkey sign-in goes, and so do
    terminals and keeping secrets.
  - Allowing the localhost origin through Related Origin Requests would let a port squatter
    (T5) collect herder.sh passkey assertions.
  - Having the daemon vouch for the browser instead would grant access just for being on the
    computer.
  - It would also add a web server and the WASM bundle to every daemon.
- **Per-computer web-PKI certificates** for a name that resolves to 127.0.0.1, as plex.direct
  does.
  - It needs a herder-run issuing service, Certificate Transparency would publish every
    machine's name, and routers that guard against DNS rebinding break it.
  - Chrome and Firefox would still prompt for it.
  - One shared private key in every daemon is not acceptable. Anyone can extract it, and the
    CA must then revoke it within 24 hours of a report, which breaks it for everyone at once.
    Until then, anyone holding the key can answer for the name on any network.

## Done when

- [ ] In Chrome (147+) and Firefox (153+), on a computer whose daemon is linked to a hub
      reachable only on the LAN or VPN, a person opens `https://herder.sh/app/` and pastes a
      link with no `wss://` address. They press Sign in, allow the prompt once, sign in with a
      passkey, and see every machine of the fleet through the hub. A reload reconnects with
      no prompt.
- [ ] With the permission in the `prompt` state, loading the page makes no request to
      loopback. With it `denied`, the web app says how to allow it.
- [ ] The bridge refuses a foreign `Origin`, a missing `Origin` and a wrong `Host` (403), and
      a fingerprint that is neither the hub's nor its own (404), each without an upstream
      dial. Tests check this.
- [ ] With the hub's address unreachable, the bridge reaches the hub through the daemon's
      herder WireGuard enrollment. A test checks this.
- [ ] The stream caps hold. A test parks 16 bridged logins on a test hub and shows the
      host's hub link still reconnects.
- [ ] A loopback `http://` origin is refused in a release build.
- [ ] Safari shows the Safari message. `bridge = "off"` and a taken port leave the daemon
      running without a bridge.
- [ ] One-tap: in Chrome on a Mac through the bridge, with no passkey in that browser, the
      person presses Approve in the herder app, which opens the Mac app's sheet. It reads "A
      browser on this computer…" with the code to compare. One tap and Touch ID sign the
      browser in with its own device key.
- [ ] Opening a `herder://login` link for a device that didn't come through this computer's
      bridge shows the ordinary sheet. A test checks this, and another checks that an older
      hub with no `device` field gets the ordinary sheet too.
- [ ] Tests use the fake adapter and a test hub. No real provider is called.

## Implementation issues (filed once the owner approves)

1. `[CONTRACT]` P40 · The bridge's port and path (with `?device=`), `waiting_login.device`,
   and `inspect_bridge` in `herder-protocol`. Additive, no version bump.
2. `[CONTRACT]` P40 · Open the client with loopback addresses held back
   (`herder-client-core`).
3. P40 · The hub caps pending logins per peer address, so a parked login doesn't hold a gate
   pass (open question 5).
4. P40 · The daemon's bridge listener (`herder-daemon`): config, admission, dialing by the hub
   link's routes, limits, logs, bridge records and `inspect_bridge`, the hub filling
   `waiting_login.device`, and tests.
5. P40 · The web app tries herder on its own computer (`herder-web`): the permission flow, the
   bridge URL, the messages with P40.30, and the wasm tests.
6. P40 · One-tap sign-in: the "on this computer" approval in the Mac, Linux and web apps'
   sheets and the TUI, built on P40.22/23.

### Dependencies

- Issues 1 and 2 (the contracts) come before 4, 5 and 6, and the hub item (3) comes before the
  bridge is on by default.
- **One-tap (6) changes `crates/herder-web/src/approve.rs` and the apps' login approval
  sheets**, which another session's child owns for P40.22 and P40.23 (orchestrating session
  `01MAJ2BJ7738AF6DPFWJ1BBW5F`). Its build must coordinate with that session, landing after
  or alongside their work rather than editing the same files in parallel.
- The no-`wss://` message is P40.30's (#1576). Issue 5 extends it.

One issue per branch and PR, as in [web-app.md](web-app.md). This spec changes nothing in the
Cloudflare tunnel or the managed tunnel.
