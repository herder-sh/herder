# Artifact previews

The hub's web viewer (`[hub.web]`) previews a published artifact by the extension of its one
entry file. Every other file shows its source under **Code** and offers **Download**.

| Extension | Preview |
| --- | --- |
| `.html`, `.htm` | The document as published, scripts included. |
| `.md`, `.markdown` | Rendered to HTML on the hub with `pulldown-cmark` (tables, task lists, footnotes, strikethrough), with light and dark typography. Raw HTML renders, but scripts never run. |
| `.svg` | The image as published, served as `image/svg+xml`. Scripts in it do not run; CSS and SMIL animation do. |
| `.jsx`, `.tsx` | A React component, run in the browser with bundled libraries. |

## React artifacts

One self-contained `.jsx` or `.tsx` file. The preview transforms it with sucrase 3.35.1
(JSX with the automatic runtime, TypeScript types stripped for `.tsx`, ES modules) and runs
it with React 18.3.1 and ReactDOM 18.3.1.

- **Entry:** `export default` a component; the preview renders it once into `<div id="root">`.
  Without a default export, render it yourself with `createRoot` from `react-dom/client`.
- **Imports:** `react`, `react-dom`, `react-dom/client` and `react/jsx-runtime` only. Any
  other import fails with a message in the preview. There are no CSS imports: use inline
  styles or a `<style>` element.
- **Assets:** inline images, fonts and media as `data:` URLs.
- **Errors:** a transform or uncaught render error replaces the preview with its message.

The libraries are vendored in `crates/herder-daemon/vendor/preview` and compiled into the
binary; nothing loads from a CDN.

## Isolation

Each preview is served under a CSP `sandbox` and the viewer frames it with
`sandbox="allow-scripts"`, so it runs in an opaque origin. It cannot read the viewer's
cookies, storage or DOM, and its requests carry no viewer credentials.

- HTML and React may run inline scripts. `default-src 'none'` blocks `fetch`, XHR,
  WebSockets, and images, fonts and media other than `data:` (`blob:` for images and media).
- Markdown and SVG run no scripts at all, and load only `data:` images, fonts and media.
- Form submission is blocked by the sandbox and by `form-action 'none'`. The viewer's
  `frame-src 'self'` stops a preview navigating its frame to another origin.

The libraries are inlined into each React preview rather than served from a hub asset route.
Measured in headless Chromium, a sandboxed frame re-fetched `immutable` hub assets on every
load, as its origin is opaque, and a `'self'` script source would let a
preview load any hub response as script. Inline costs about 350 KB per preview load and no
extra requests.

CSP does not cover WebRTC, and Chromium has neither a CSP `webrtc` directive nor a
Permissions-Policy for it. A scripted preview could otherwise send STUN/TURN traffic, and
data with it, to any host. Markdown and SVG previews run no scripts, which closes this for
them. HTML and React previews get a guard script before any of their own code that removes
`RTCPeerConnection` and its aliases. This is defense in depth only: an artifact can still add
a `srcdoc` child frame, whose own scripts get a fresh `RTCPeerConnection`, and Chromium does
not apply `frame-src` to `srcdoc`. The remaining risk is that a published HTML or React
artifact can send data out over WebRTC. It cannot use the viewer's cookies or read the viewer
page, so it can only send what it already contains or what the viewer types into it.

`design/artifacts/previews/check.cjs` verifies rendering, interaction and the blocked network
paths in Chromium.
