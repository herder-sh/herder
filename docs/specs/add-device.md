# P46 · Add a device, redesigned

The owner found adding devices chaotic: a `+ Add` menu with "A device of yours", "A machine"
and "This Mac" that nothing explained; a sheet whose Phone, Browser and Computer tabs all
showed one giant `herder://fleet` link; and a web page that asked for that link to be pasted
and failed vaguely. This replaces all of it with one entry point and one guided flow.

Mockup (light and dark, Mac, iPhone, web), approved for building on 2026-12-30:
https://herder.minvs.one/a/01MB3NQNHXXG7NMWDYY7BY4MXZ

References studied: WhatsApp Web and Signal desktop linking, Telegram and Discord QR login,
1Password's Set up another device, Tailscale's Add device and device approval, Apple Quick
Start and Apple TV sign-in, the OAuth device flow (RFC 8628: YouTube, Plex, `gh auth login`).
Every good flow has the new device show a short code that a trusted device approves; nobody
pastes an address.

## The flow

- **Hub › Add**: one button on Mac, iPhone and Linux, and in the web app's Hub. The menu is
  gone. On Devices it opens on the device choices; on Machines, on *A computer to run agents*.
- **What are you adding?** Three choices:
  - **Your iPhone or iPad** (on iPhone: *Another iPhone or iPad*) — "Use herder on your phone".
  - **A web browser** — "Use herder at app.herder.sh on any computer".
  - **A computer to run agents** — "A Mac or Linux computer, or this Mac".
- Each choice shows the one step to take on the new device:
  - **Phone**: "On your phone, open herder and tap **Set up from my other device**." The
    nearby request (six digits to compare, Not now / Approve) shows in place. "Can't find it?
    Show a QR code" reveals the `herder://fleet` QR with its one instruction; the link is not
    the headline any more. Linux has no nearby pairing, so it shows the QR at once.
  - **Browser**: "On that computer, open **app.herder.sh** and click **Sign in**. Enter the
    code it shows." Typing the code (iPhone: or scanning the browser's QR) looks the login up
    with `inspect_login` on the hub and approves it with `approve_login` after showing what
    asked. Linux has no passkey, so it says to approve on a Mac or iPhone.
    - **Reachability**: under the field, one line names the computers whose browsers reach the
      hub today: the machines of the fleet, which run herder linked to it. "On any other
      computer, install herder first."
    - **No herder on that computer?** Says why plainly (the hub is on the home network only, so
      a browser reaches it only through herder on its own computer) and what to do. When the
      hub has a browser-reachable `wss://` address, it offers **Copy link** (iPhone: Share) of a
      sign-in link `https://app.herder.sh/#join=<the herder://fleet link>`, which the web app
      opens without pasting.
  - **Computer**: *This Mac* / *Another computer* on a Mac that doesn't run agents yet;
    otherwise only the latter. "On that computer, run `curl -fsSL https://herder.sh/install |
    sh`. It prints a link. Paste it here" (iPhone: scan its QR or paste). Kubernetes and
    "already runs herder" sit under **Other ways**. The approval after it is Add machine's,
    unchanged, and its failures say what to do in one sentence.
    Linux has no passkey to own the new computer with, so its step says to open the printed
    `herder://own` link in herder on a Mac or iPhone; pasting a link from a device you use
    (Add machine) sits under Other ways.
- Every choice ends on what now works.

## The web sign-in page

- **Sign in to herder**, one **Sign in** button. Inside the click the page probes herder on
  this computer (the bridge, `docs/specs/web-local-bridge.md`). The probe now answers with the
  machine and hub that daemon is linked to (P46.1), so the page needs no link: it starts the
  code sign-in (`start_login`) to the hub through the bridge, shows the code and a QR of its
  `herder://login` link, and **Approve in herder on this computer** (one-tap, as specified in
  web-local-bridge.md). It waits for approval and signs in.
- **herder isn't running on this computer**: "A browser reaches your hub through herder on the
  same computer. Open herder here, or install it, then try again." Try Again, Install herder,
  and the way out for a borrowed computer (a sign-in link from Hub › Add › A web browser).
- **Can't reach &lt;hub&gt;**: herder here runs but doesn't reach its hub. "Join your home
  network, or turn on Remote access on &lt;hub&gt;, then try again."
- **Opened from a sign-in link** (`#join=`): "Sign in to &lt;hub&gt;" with the passkey, as a
  pasted link signs in today. The fragment never reaches app.herder.sh's server.
- Pasting a link stays possible under "Have a link?", for links from older apps.
- The code's QR and the one-tap approval carry a `herder://login` link. The page knows the hub
  only by the probe (fingerprint, name, host id), not by address, so the link names it
  `hub://<host id>`; the apps find it among their machines by fingerprint. A hub that never
  said its host id gets no link, and its code is typed.
- On the web app, a phone's choice shows the QR code at once, as on Linux: a browser has no
  nearby pairing.

## Decisions

- No herder-run service: app.herder.sh stays static files. The browser learns the hub from
  herder on its own computer, or from a link.
- The bridge names its hub only to the origins it already admits (`https://app.herder.sh`,
  and loopback pages in debug builds). Any local process could read the same from herder's
  config, so it reveals nothing new.
- A host doesn't otherwise know its hub's name or host id, so the hub's hello to a host
  (`HubHello`) now carries both (`host_id`, `host_name`, optional, absent from older hubs).
  The host keeps them in memory; the probe names the hub by fingerprint alone until the hub
  has said hello since the daemon started, and the web app then says "your hub".

## Work items

- P46.1 `[CONTRACT]` The bridge's probe names its machine and hub (`herder-protocol` relay
  module, `herder-daemon` bridge).
- P46.2 Mac, iPhone and Linux: one Add button and the guided sheet.
- P46.3 Web: sign in with a code through herder on this computer; `#join=` links; the web
  app's Add sheet follows P46.2.

## Done when

- Hub has one Add button on every app; its sheet asks "What are you adding?" with the three
  choices and shows only the one step for each, as in the mockup.
- A browser on a computer running herder signs in at app.herder.sh with no link: Sign in,
  then the code approved on another device or in herder on that computer.
- Each can't-reach case says its cause and one fix in plain words.
- Screenshots of every state, Mac or iPhone and Linux, light and dark.
