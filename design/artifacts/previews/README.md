# Artifact preview check

Fixtures and a Chromium check for the hub's Markdown, SVG and React previews. The supported
formats and the React artifact contract are in
[docs/artifact-previews.md](../../../docs/artifact-previews.md).

With Node.js, Playwright and Chromium installed, run from the repository root:

```sh
CHROMIUM=/usr/bin/chromium SCREENSHOTS=/tmp/previews node design/artifacts/previews/check.cjs
```

The check publishes [tasks.tsx](tasks.tsx), [notes.md](notes.md), [flow.svg](flow.svg) and
generated probe artifacts to a real hub web listener, served by the ignored
`hub::web::tests::serve_preview_fixtures` test. It then:

- toggles a task in the React preview and checks Markdown and SVG rendering, saving
  screenshots at 1440 px (light) and 390 px (dark) wide;
- runs an HTML and a React probe, framed by the viewer and opened directly, and checks that
  each has an opaque origin, cannot read the viewer's cookies, DOM or storage, and that
  `fetch`, image loads, form submissions to the hub and to another origin, and a WebRTC
  STUN request all fail;
- checks that scripts in an SVG preview do not run;
- checks that a Markdown preview runs no scripts or event handlers, and that its images,
  meta refresh and form send nothing.

A loopback server stands in for another origin, and a UDP socket for a STUN server. The check
fails if either receives a probe request. It does not cover a `srcdoc` child frame, which
still reaches WebRTC; see [docs/artifact-previews.md](../../../docs/artifact-previews.md).
