# Artifact panel: select, comment, edit

Status: approved by the owner on 2027-01-02 ("ok build everything"). Mockup:
https://herder.minvs.one/a/01MB4730S2SPDVPGGE155T6CQK

An artifact opens beside the session, like Claude.ai's artifacts panel. The user can comment on
any part of it: a text range, a region of a picture or recording, or an element of an HTML or
React page. They can also edit Markdown, text, code and HTML in place. Comments go to the agent
as one message with their anchors. The agent's next version comes back with each comment
marked addressed or open.

## Screens

- **Mac, Linux, web:** Open on an inline artifact docks a panel to the right of the session.
  The list pane folds away, as ⌘\ does today, and Esc closes the panel. The panel header has
  the title, a sub line (type · size · link state · the "Version N of M" menu) and these
  controls: Comment (toggle, key C), Edit, Compare, open in viewer, ⋯, close. The body is the
  artifact canvas, with a 300 pt comment rail on its right. The full-size viewer stays,
  reached from ⋯.
- **iPhone:** the panel is a sheet (medium and large detents) over the session. It has two
  tabs, Document (or Picture or Page) and Comments · N. The bottom bar holds Comment, Edit
  and Send N. The comment field docks right above the keyboard, inside the sheet, because a
  sheet never opens a sheet. The selection menu gains Comment. Pictures and pages use the
  Comment button, then a tap or a drag.
- **Rail:** the count and a filter (Unresolved by default; All; Resolved), then one row per
  comment. A row shows its number (accent circle), You · relative time, and its state on the
  right. Under that is the anchor: the quote in secondary text, a borderless crop thumbnail
  about 150 pt wide for a region, or a monospace CSS path plus the element's text. Then the
  body, and the agent's note ("↳ Agent …") once there is one. Hovering a row lights its
  anchor, and the other way round. The footer reads "Goes with your next message" with
  Send now, or after a new version "3 addressed · 1 open" with Resolve addressed.
- **Anchors on the canvas:** text is underlined 2 px in the accent colour, with a superscript
  number; an addressed anchor turns grey. A region is a 2 px accent box with a numbered pin
  on its top-left corner. While a box is being drawn it is dashed with no fill. An element
  gets a 2 px accent outline 6 px outside it, with a numbered pin outside. In Comment mode,
  hovering shows a dark label, e.g. `button.cta · 236×40`, and clicks no longer reach the
  page.
- **Composer:** unsent comments for an artifact are one chip: "Launch announcement · 4
  comments · version 2". It uses the existing passage-comment chip style (grey fill,
  accent bar, ×). An unsent edit is a chip too: "Your edit to … · version 3 → 4 · 1 line
  changed". Sending a message sends the chips with it; Send now sends them alone.
- **Transcript:** a sent message with comments draws as a comments block. It has a
  header ("4 comments on **Title** · version 2") and a numbered list of the quoted anchors,
  each with its comment, plus the typed text. The inline artifact caption shows
  "Shown beside" while the panel shows that artifact.
- **Edit:** Markdown and plain text become editable in place on the rendered page, which is
  outlined in the accent colour. Code, HTML, JSX/TSX and SVG open as source, with the
  preview a toggle away (Text | Source). The edit bar shows "Your changes: N lines", Cancel
  and **Save as version N+1**. Pictures, recordings and PDFs offer Comment only.
- **Versions:** the version menu lists each version with who made it (Agent or You) and
  what came of its comments ("4 comments, 3 addressed"). It also has Compare with…, and
  Restore version N, which publishes that version again as the next one.
- **Compare:** two version menus ("Comparing version 2 with version 4"), a Changes | Side by
  side toggle, and ↑ ↓ to step through changes. Removed text is struck through in the danger
  colour and added text is underlined in the success colour. Pictures compare side by side.

## Data

### Anchors [CONTRACT]

A comment points at one place in one version: the version on screen when it was made.

| Anchor | Fields | Re-finding it on a newer version |
| --- | --- | --- |
| `text` | `quote` (≤ 1 KB), `prefix` and `suffix` (≤ 32 chars each), `start`/`end` byte offsets in the version's source, when known | Exact quote with matching context, then the quote alone, else shown as "on version N" |
| `region` | `x, y, w, h` as fractions 0–1 of the picture (`w = h = 0` is a point); `t` seconds, for a recording | None: it stays on its version |
| `element` | `selector` (CSS path), `text` (≤ 200 chars), `html` (≤ 1 KB of outer HTML), `box` as fractions of the page, `viewport_width` | Selector, then the same tag with the same text, else "on version N" |
| `whole` | none | Always the current version |

### Comment [CONTRACT]

```
ArtifactComment {
  comment_id,            // client-made ULID
  artifact_id, version_id,
  anchor,
  body,                  // ≤ 4 KB
}
```

A comment's state is derived, not stored:
- `draft`: kept on the client only, in the session's draft beside passage comments.
- `sent`: in a user message, with no version of the artifact published since.
- `addressed`: a later publish's `comment_replies` says it changed that part.
- `open`: a later version exists, and that publish either replied `changed: false` or did not mention the comment.
- `resolved`: set by `ResolveArtifactComment`; a person can reopen it.
- A person's own later version that changes the anchored text shows "Changed by you in vN". That doesn't resolve the comment.

### How comments reach the agent [CONTRACT]

- `CommandBody::SendPrompt` gains `artifact_comments: Vec<ArtifactComment>`, defaulting to
  empty, so old clients still work. `ItemBody::UserMessage` keeps them, with the same
  default, so every client can draw the comments block.
- A region comment's crop goes with the same prompt as an image. The client crops it and
  sends it in `images`; the comment names it as `crop: Some(index)`.
- The daemon renders the comments into the text the agent receives, so any CLI sees them:

  ```
  4 comments on the artifact “Launch announcement” (<artifact_id>, version 2).
  Revise those parts, then publish the next version with `artifact` and, in
  `comments`, say for each id whether you changed it and how.

  [c1] text: “in under a second” (line 3)
       Can we say “in about a second”? ...
  [c2] region 40% × 11% at 6%, 41% of checkout.png (crop attached as image 1)
       ...
  [c3] element main › div.hero › h1, “Plans that grow with your team”
       ...
  ```
- The `publish` tool (herder-tasktools schema) gains an optional `comments`:
  `[{ id, changed: bool, note }]`. `EventBody::ArtifactPublished` carries these as
  `comment_replies`, defaulting to empty.
- `CommandBody::ResolveArtifactComment { session_id, comment_id, resolved: bool }` is
  journaled as its own event.

### Your edits [CONTRACT]

- `CommandBody::PublishArtifactVersion { session_id, artifact_id, base_version_id, file }`.
  The session's host publishes it to the hub like an agent's version, under the same head
  check. A stale base is refused as a conflict, and the client offers to reload the newer
  version. The resulting `ArtifactPublished` event's `by` names the person.
- The agent sees a unified diff against the version before the edit, prepended to the next
  prompt in that session: "You edited “Title”: version 3 → 4", then the diff, capped at
  16 KB with a note if cut. The daemon does this when it delivers the next prompt.

### Versions

Versions, heads and `base_version_id` already exist (#1728, #1739, #1741). Compare runs on the
client: a word diff of text sources and the rendered Markdown, and pictures side by side.

## Per client

- **Mac and iPhone:** a `WKWebView` over the preview the app already fetches
  (`get_attachment` with `preview`), plus an injected picker script for selections, elements
  and boxes, reporting over a `WKScriptMessageHandler`.
- **Linux:** `AdwOverlaySplitView` with WebKitGTK and the same injected script, reporting
  over a user content manager message handler.
- **Web (app.herder.sh):** the viewer adds a picker script to the preview it serves. The
  script reports by `postMessage`, and the viewer accepts messages only from that frame's
  window. No new permission goes into the sandbox.
- **TUI:** renders the comments block as text.


## Decided in P48.1 (#1784)

The wire shapes clients build against:

- `ArtifactComment { comment_id, artifact_id, version_id, anchor, body, crop }` and
  `ArtifactAnchor`, tagged by `kind`: `text { quote, prefix, suffix, start, end }`,
  `region { x, y, w, h, t }`, `element { selector, text, html, box, viewport_width }` and
  `whole`. The limits are constants in `herder-protocol` (`MAX_ARTIFACT_COMMENTS` = 100 per
  prompt, `MAX_ARTIFACT_COMMENT_BYTES`, `MAX_ANCHOR_*`), checked by `ArtifactComment::check`;
  the daemon refuses a prompt that breaks them with `bad_request`. An element's selector is at
  most 1 KB, a limit the table above left open. A newer anchor kind decodes as `unknown`.
- A comment must be on a version of an artifact the session published. `text` may be empty
  when a prompt carries comments.
- The agent sees comments labelled `[c1]`, `[c2]` … by their place in the prompt. In the
  `publish` tool's `comments`, it answers by that label or by the full comment id. A label
  means the latest prompt that sent comments on that artifact. An answer naming no comment
  sent on that artifact in the session is dropped, never journaled.
- `resolve_artifact_comment` journals `artifact_comment_resolved { comment_id, artifact_id,
  resolved }`, `by` the person, and is answered `applied`; `not_found` for a comment no
  prompt of the session sent.
- `publish_artifact_version` is answered `artifact_version_published { version, url }`.
  It is refused with `conflict` for a stale base (checked on the host and again by the hub),
  `not_found` for an artifact the session did not publish with a version, `bad_request` for a
  file a prompt could not carry, `unavailable` while the hub is not connected or cannot take
  it, `forbidden` when the hub refuses it, and `unsupported` when the hub no longer publishes.
  The new version keeps the artifact's latest title.
- The agent is told of every person's version published since its last prompt, at the start
  of its next one; a retry of that prompt tells it again. The diffs together are cut at 16 KB.
- Queued prompts keep their comments across a restart (store schema v25), and merging queued
  prompts keeps them, with each crop renumbered past the images of the prompts before.
- Derived state for clients: `herder_client_core::artifact_comment_states(events)` (FFI
  `artifact_comment_states`). A person's own version never answers a comment; it is reported as
  `edited_in`.
