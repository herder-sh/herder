# Web artifact examples

The same three artifacts written two ways:

- [before/](before) as an agent wrote them before herder supplied Tailwind and icons: bespoke
  CSS, emoji, inline styles and a hand-drawn chart.
- [after/](after) with what agents now get offline: Tailwind classes and lucide icons in
  [ci-report.html](after/ci-report.html) and [tool.html](after/tool.html), and Recharts,
  `@/components/ui` and `lucide-react` in [dashboard.tsx](after/dashboard.tsx).

What herder provides, and how, is in
[docs/artifact-previews.md](../../../docs/artifact-previews.md); agents read the short
version in the `publish` tool's description and `herder artifact guide`.

## Browser check

With Node.js, Playwright and Chromium installed, build herder and run from the repository
root:

```sh
cargo build -p herder
CHROMIUM=/usr/bin/chromium node design/artifacts/web/check.cjs "$(mktemp -d)"
```

For each example in `after/`, the check renders the page `herder artifact preview` serves,
under the same CSP as a published preview, at 390 and 1280 px wide in light and dark. It
fails on any network request, console error or sideways scroll, then drives the dashboard's
tabs and select, the tool's inputs, and counts the report's icons. It writes the screenshots
to the given directory. Set `BEFORE_HERDER` to a herder built from an earlier main to render
`before/` the same way; its faults are reported, not failed.
