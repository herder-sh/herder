# Artifact kit

Optional CSS for the self-contained HTML pages agents publish. The kit itself lives in
[kit.css](../../../crates/herder-daemon/src/artifact_kit/kit.css), and the agent guide in
[guide.md](../../../crates/herder-daemon/src/artifact_kit/guide.md). Both are compiled into
herder:

- `herder artifact guide` prints the guide.
- `herder artifact kit` prints the CSS.
- `<link rel="stylesheet" href="herder:kit">` in a page is replaced by the CSS when the page
  is published or previewed. `href="herder:fonts"` also embeds Inter and JetBrains Mono.
- `herder artifact preview page.html` serves the page on localhost, through the hub's own
  viewer and sandbox.

The look follows herder's apps: native greys, hairlines, one blue accent, status as a small
square beside a word, and mono numbers. Chart series `--c1` to `--c6` pass the colour-blind
separation checks for adjacent series in light and dark.

## Examples

[examples/](examples) has three pages built with the kit (a CI report, a decision document
and a storage calculator) and one that ignores it ([custom-herd-day.html](examples/custom-herd-day.html)).
They use the placeholder, so open them with `herder artifact preview`, not straight from disk.

## Browser check

With Node.js, Playwright and Chromium installed, build herder and run this from the
repository root:

```sh
cargo build -p herder
CHROMIUM=/usr/bin/chromium node design/artifacts/kit/check.cjs "$(mktemp -d)"
```

For every example, the check renders the page that `herder artifact preview` serves. It does
this at 390 px and 1280 px, in light and dark. It fails if a page scrolls sideways or loads
anything from the network, and it drives each page with the keyboard. It writes the
screenshots to the given directory.
