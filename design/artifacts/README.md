# Web artifact preview

Open [index.html](index.html) directly in a browser from this checkout. Switch between
**Preview** and **Code**, pick one of the three versions, or download its original HTML.
In the latest preview, switch to **Short break** and try **Start**, **Pause** and **Reset**.
The chrome uses the herder palette from [Theme.swift](../../apple/HerderKit/Sources/HerderKit/Design/Theme.swift)
and follows the browser's light or dark appearance. The timer supplies its own styling.

| Desktop · 1440 × 900 | Phone · 390 × 844 |
| --- | --- |
| ![Desktop viewer](screenshots/desktop.png) | ![Phone viewer](screenshots/phone.png) |

## Browser check

With Node.js, Playwright and Chromium installed, run the following from the repository root.
Set `CHROMIUM` to the system executable or omit it to use Playwright's browser.

```sh
CHROMIUM=/usr/bin/chromium node design/artifacts/check.cjs
```

The check regenerates both screenshots, exercises the timer and versioned source and download
with the browser offline, then verifies sandbox behavior online against a loopback server.
It checks that the frame has an opaque origin, cannot read the parent document or use local
storage, and sends zero HTTP requests for fetch, image loads and frame navigation.

## Hub integration

The synthetic records in [viewer.js](viewer.js) provide the version ID, picker label and
original HTML text. Replace this list and `timerSource` with hub-provided artifact metadata
and the selected immutable version's source. Resolve latest and pinned links to a version
on entry, and use that same selection for the picker, Code, Preview and Download. Keep the
original bytes for download and show decoded source through `textContent`. Construct preview
documents separately so the viewer controls their policies. Format-specific rendering and
bundled libraries belong in the hub implementation.

The prototype uses a script-only iframe sandbox, a data document with an opaque origin,
and CSP for resource loads, connections and navigation. The browser check covers those
HTTP paths in Chromium. CSP does not cover every browser networking API, including WebRTC.
The hub previews remove `RTCPeerConnection` before artifact scripts run and run no scripts in
Markdown or SVG. A `srcdoc` child frame in an HTML or React artifact still reaches WebRTC, so
such an artifact can send out what it contains or what a viewer types into it. It never
gets the viewer's cookies or page. See
[docs/artifact-previews.md](../../docs/artifact-previews.md#isolation).
