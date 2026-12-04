# Selected-passage comments

- `passage-comments-{390,680}-{light,dark}.png`: the shared Apple views rendered by
  `PassageCommentScreenshotTests` on macOS at narrow and desktop widths. These are view
  snapshots, not iOS Simulator captures.
- `passage-comments-mac-{one-line,multiline}.png`: the actual selection text view and its
  SwiftUI child-window overlay, composited at their window coordinates. The test checks that
  the control is below the selection's last line and accepts hits outside the text view.
- `passage-comments-linux.png`: the GTK session after selecting an assistant passage,
  opening Comment on Selection, entering feedback, and adding it to the composer.

Regenerate the Apple snapshots:

```sh
HERDER_SCREENSHOT_DIR="$PWD/docs/screenshots/p0-0-comment-selection" \
  swift test --package-path apple/HerderKit --no-parallel --filter PassageCommentScreenshotTests
```

Regenerate the GTK snapshot on Linux with GTK 4, libadwaita and Xvfb installed:

```sh
HERDER_SCREENSHOT_DIR="$PWD/docs/screenshots/p0-0-comment-selection" \
  xvfb-run -a cargo test -p herder-gtk passage_comments_reach_the_session_composer
```

The session command on Mac is **Comment on Selection**, default shortcut **⇧⌘M**. It is
available only for a nonblank assistant selection. On Linux it is in the selected label's
context menu. Quotes and comments use ordinary prompt text; no protocol changes are needed.
