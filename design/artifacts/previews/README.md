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
- runs an HTML, an SVG and a React probe, framed by the viewer and opened directly, and
  checks that each has an opaque origin, cannot read the viewer's cookies, DOM or storage,
  and that `fetch`, image loads and form submissions to the hub and to another origin fail;
- checks that a Markdown preview runs no scripts or event handlers, and that its images,
  meta refresh and form send nothing.

A loopback server stands in for another origin; the check fails if it receives any request
for a probe URL.
