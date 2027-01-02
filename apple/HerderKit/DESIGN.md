# herder design system (Apple apps)

The tokens and components every macOS and iOS screen is built from. The code is in
`Sources/HerderKit/Design/`. `DesignGallery` draws real screens built only from them:
Providers with a hub login and a machine login of one email, that hub login's removal, a session
with its composer, and Machines. `DesignGalleryScreenshotTests` renders them in light and dark
at a Mac's and an iPhone's width (`design-gallery-{mac,iphone}-{light,dark}.png` in the
`herderkit-screenshots` artifact), and again with the longest names they must survive (a
40-character email, a 60-character title, a long path and branch) as
`design-gallery-stress-{mac,iphone}-{light,dark}.png`. Check a change against the stress shots
at 1:1, not the page's thumbnail.

The look is the Mac's own, as System Settings and Raycast draw it: grouped rows in rounded
boxes on the window, white on a grouped grey (#F2F2F7) in light and lighter on a near-black
window (#161616) in dark, hairline separators, the system font at 13 pt, the system
blue only on the one default action, links and focus, and colour otherwise only as a small dot
or glyph beside a word.

A screen draws nothing by hand that a component here already draws. If you need something
that is not here, add it here first, with its doc comment and a gallery sample, in its own PR.

## Principles

1. **Calm by default.** Neutral greys, grouped rows, hairlines, no shadows on the page, no
   gradients, no tinted boxes, no cards inside cards. A screen uses colour only to mean
   something, and then only as a dot or a glyph.
2. **One obvious primary action.** At most one `.primary` button per page, sheet or card.
   Everything else is `.secondary`, `.ghost` or inside a `MoreMenu`.
3. **Say what is true now.** The page header carries a live status sentence ("5 accounts · 1
   needs sign-in"). What a page is *for* goes in its empty state or an `InfoButton`, never
   under the title.
4. **Detail behind disclosure.** Ids, paths and rarely needed facts go in an `AboutSection`,
   a `KeyValueList` on the object's page, or a tooltip. Lists show what tells items apart.
5. **Things that look alike must not read alike.** When two objects share a name but live in
   different places (a hub login and a machine login with one email), each carries a
   `ScopeTag`.
6. **Destructive actions name the object, the scope and the consequence.** Every removal goes
   through `DestructiveConfirmation`: the exact object with its identity, where it is removed
   from, what that reaches ("every machine on hub studio" vs "only trash-can-01"), what else is
   lost, and whether it can be undone. Fleet-wide or irreversible removals make the user type
   the name. Never a bare `confirmationDialog` or `alert` for a removal.
7. **Every problem carries its fix.** A warning or danger `Callout` has its action beside it.
8. **State is never colour alone.** A glyph or a word goes with every status colour.
9. **Native first.** It should look like the Mac made it: System Settings' grouped rows,
   push buttons, sheets; the system font, SF Symbols, native `Menu`, `Picker`, `Toggle` and
   keyboard shortcuts; 44 pt hit areas and Dynamic Type on iOS (`hitTarget()`).

## Tokens (`Theme.swift`)

### Colour roles

Every role has a light and a dark value (`Color(light:dark:)`, or `Color(light:darkWhite:)` for
the dark ramp's translucent whites). No view uses a literal colour. The dark values are the one
ramp every herder app shares (Mac, iPhone, Linux, web, TUI): canvas #161616 · pane #1C1C1C ·
card #262626 · raised #2E2E2E · hover white 5% · selected white 9% · stroke white 8% ·
stroke-strong white 14% · text #F2F2F2 · secondary #9A9A9A · tertiary #808080 · accent #0A84FF ·
attention #FF9F0A · danger #FF453A. The apps are dark only for now.

Screens use only these roles: no `Color(red:)`, `Color(light:dark:)`, hex literal or
`.orange`-style system colour outside `Theme.swift`, so that custom themes can later restyle
every screen from one place. A colour no role covers is added here first. A colour that comes
from data, such as a project's chosen background, goes through `Color(rgb:)`.
`scripts/colours.py` fails CI on a new hard-coded colour in the Apple, Linux and TUI sources;
the few files that still have some are in `scripts/colours-baseline.txt`, whose counts only go
down.

| Role | Tokens | Use |
|---|---|---|
| Surfaces | `canvas` (the window) < `pane` (sidebar, list pane) < `card` (a group of rows); `sheet` < `cardInSheet` | Grouped, as iOS and macOS draw it: white groups on grey in light (`canvas` #F2F2F7, `card` #FFFFFF), lighter groups on near-black in dark (`canvas` #161616, `card` #262626). Paint the layer with `.layer(_:)` / `.ground`, a group with `.card` or `surface()`. |
| Fills | `raised`, `hover`, `selected`, `control`, `field` | A badge's ground, a code block; a row under the pointer (every list alike); a selected row, tab or segment (grey, never blue); a push button's face; a text field's ground. |
| Monograms | `monogram`, `onMonogram` | A person's initials (`Avatar`), a project's initial without a picture (`ProjectIcon`), the personal agent's mark (`AgentMark`): one neutral disc for all, so colour stays for state. A picture the person or project chose replaces it. |
| Borders | `stroke`, `strokeStrong` | 1 pt. `stroke` for groups and the separators between rows; `strokeStrong` for push buttons, fields and badges. |
| Text | `text`, `secondary`, `tertiary` | Titles and values; descriptions, a row's second line, values beside labels; meta, hints, column titles. |
| Accent | `accent`, `onAccent`, `accentSubtle`, `accentBorder` | The system blue: the one default button, links, focus, a switch that is on, a selected choice, a hub's scope glyph. Nothing else is blue. |
| Status | `attention`, `failure`; `success`, `running`, `waiting`, `idle`, `merged`, `limit`, `child` (neutral) | A glyph beside a word, never a box. `attention` is needs you, and warnings: the only coloured state. `failure` is work that stopped until a person acts (a failed turn, a failing check); `danger` is an action. Everything else is grey: working, waiting, done, idle, and an offline or connecting machine, which nobody has to act on. See the status words below. |
| Danger | `danger`, `dangerStrong` | A danger button's red label, destructive menu items, an irreversible removal's glyph; the solid fill of the button that carries out a removal once its name is typed. |
| Chat | `bubble`, `onBubble`, `onBubbleCode` | The user's messages. |

`Tone` maps a meaning to its dot's or glyph's colour and its symbol (`foreground`, `symbol`):
`.neutral`, `.info`, `.success`, `.warning`, `.danger`, `.custom(Color)`. A tone never fills a
box. `Urgency.tone` maps a state. Its symbols are line glyphs and never a triangle; a `.warning`
`Callout` leads with the attention dot.

### Status words (every app)

| State | Glyph (`StatusGlyph`) | Words |
|---|---|---|
| Working | a small grey arc that turns | "Working · 3m" |
| Needs you | the attention dot, the only coloured state | "Needs you"; a row under a Needs you heading says what is asked: "Question", "Approval" |
| Waiting (clears itself: a queue, a usage limit) | a clock, grey | "Waiting · until 21:20", "Waiting for its turn" |
| Done | a checkmark, grey | "Done" |
| Idle | a hollow circle, tertiary | "Idle" |
| Offline | a dashed circle, tertiary (`OfflineGlyph`) | "Offline · 13 min ago" |
| Connecting | a dotted circle, tertiary | "Connecting…" |
| Failed (work stopped, a person must act) | an exclamation circle in `failure` | one plain sentence and a text action |

Usage is "38% used", never "% left"; its windows are "Session" and "Weekly". A machine waiting
for a passkey is "Ready to sign in". Routine notices (didn't catch that, microphone blocked,
file too large, an unpaired machine, a usage limit) are secondary text with a neutral glyph and
at most one text action: never red, never a triangle, never a banner.

### Type

| Token | Mac | iOS | Use |
|---|---|---|---|
| `Theme.page` | 15 bold, in the toolbar | title 2 bold | A page's title |
| `Theme.heading` | 13 bold | headline | A sheet's, an empty state's, a confirmation's title |
| `Theme.title` | 13 semibold | headline | A section header over a group |
| `Theme.label` | 13 medium | body | A row's title, a form label |
| `Theme.body` | 13 | body | Body text, values |
| `Theme.meta` | 11 | footnote | Times, counts, hints, a row's second line |
| `Theme.caption` | 11 | caption | Badges, column titles |
| `Theme.figure` | 10 | caption 2 | The figure under a sparkline ("CPU 34%"), the word under a count |
| `Theme.mono`, `monoSmall` | footnote / caption mono | same | Ids, versions, paths, code only |

Numbers that line up use `monospacedDigit()`. Sentence case everywhere: titles, buttons, section headers. Never all caps.

### Space, radius, height, motion

- **Space** (`Space.p4` … `p48`): multiples of 4 pt. `p2` and `p6` only between an icon and
  its label. Page margins: `Theme.margin` (24 Mac, 16 iOS); cells: `Theme.cellPadding` (12).
- **Radius**: `xs` 4 · `sm` 6 buttons, fields, menu rows (all of them on the Mac) · `md` 8
  buttons on iOS · `lg` 10 groups, callouts, empty states · `xl` 14 sheets, popovers, the
  composer. Badges are capsules.
- **Elevation**: a group is `surface()`: one step off the window plus a 1 pt border. Only what
  floats over the page (a sheet, a popover, a toast) adds `floating()`, the one shadow.
- **Rows**: `Theme.rowHeight` 36 / `tallRowHeight` 52 on the Mac (44 / 60 on iOS).
  `Theme.settingsWidth` (680) is a settings page's centred column, as System Settings'.
- **Control heights** (`ControlHeight`, by `controlSize`): sm 22 / md 28 / lg 32 on the Mac;
  30 / 36 / 48 on iOS. `HeaderControl.height` is md.
- **Motion**: `Motion.quick` (hover, press), `.standard` (disclosure, sort), `.emphasis`
  (something arriving), `.move` (a card sliding to its new place on a board, a spring with no
  overshoot; `Motion.move(reduceMotion:)` gives `.crossfade` under Reduce Motion, where the card
  fades between its places and only its neighbours shift, with the same short ease). Nothing loops
  but the running glyph, nothing bounces, and nothing lands with a highlight.

## Components

Each has a doc comment in its file saying when to use it. Do / don't in short:

### Button (`Buttons.swift`)
The Mac's push buttons: a flat face, a 1 pt border, 6 pt corners, no glow. `.primary` is the
default button in the system blue; `.secondary` a plain push button; `.ghost` borderless;
`.danger` a push button with a red label; `.dangerSolid` red label until the removal can go,
then solid red.
`Button(…).buttonStyle(.primary | .secondary | .ghost | .danger | .dangerSolid)`, sized with
`.controlSize(.small)` (sm) or the default (md), `.large` for full width (give the label
`.frame(maxWidth: .infinity)`).
- Do: one `.primary` per view; verbs in sentence case for actions ("Add account"); "…" when it
  opens something that asks more.
- Do: `.danger` to *open* a removal; `.dangerSolid` only inside `DestructiveConfirmation`.
- Don't: colour a button by hand, or put two primaries side by side.
- Wrappers kept for existing code: `PaneButton` (header, md), `PillButton` (sm),
  `SettingsButton`, `DangerButton`, `WideButton`, `ActionButton` (async; full-width lg on
  iOS, a push button of its title's width on the Mac: put a pair after a `Spacer`, as a Mac
  sheet's or alert's trailing buttons).

### IconButton (`Buttons.swift`)
`IconButton(symbol:help:shortcut:bordered:role:action:)`. `help` is the tooltip and the
VoiceOver label. Ghost by default; `bordered` alone on a card. `IconButtonStyle` gives a `Menu`
or `ShareLink` the same look.
- Don't: an icon button for an action whose icon is not universally understood; label it.

### Badge and ScopeTag (`Badge.swift`)
`Badge(_:symbol:tone:dot:)`: secondary text with an optional glyph in the tone's colour, as
System Settings writes a row's facts: no pill, no outline, no fill. `dot: true` makes it a
state: a coloured dot and a word ("● Connected").
`ScopeTag(Scope)` with `Scope.hub(name)`, `.allMachines`, `.machine(name)`, `.device`,
`.bot(name, machine:)`: each its own glyph and words, the glyph grey for every scope (colour is
kept for state), so hub and machine rows never look alike. `Scope` also gives `place`, `reach` and `isFleetWide`.
- Do: one or two words; a `ScopeTag` on anything that exists in more than one place.
- Don't: a badge for a default, a badge as a button, a sentence in a badge.
- Wrappers: `StatusChip`, `Chip`, `Pill`.

`CountBadge(count:)`: how many things wait on the person, as the attention dot, then the
number in secondary text ("Needs you ● 2"): Tasks' Needs you, the sidebar's Tasks,
`SectionHeader(needsYou:)`. No capsule, pill, fill or red; every other count is tertiary text
beside its title.

### SectionHeader (`SectionHeader.swift`)
`SectionHeader(title:count:tint:needsYou:trailing:)` or `SectionHeader("Accounts", count: 3)`;
`needsYou: true` over what waits on the person puts its count after the attention dot. The
heading itself stays in `text`, never orange.
- Do: sentence case, a count, at most one small trailing action or a `MoreMenu`.
- Don't: uppercase eyebrow text, subtitles, full-width bands. `SectionHeading` is the older
  name, drawn the same, so every section of a page or sheet has one emphasis.

### Data table and rows (`SortableTable.swift`)
`SortableTable(id, rows:, sortedBy:, columns:, open:, menu:)` with `SortableColumn(title,
width:, alignment:, truncation:, value:, cell:)`. `DataRow(title:subtitle:titleTruncation:
open:leading:accessories:menu:)` for short lists of objects, in a `SettingsGroup` with
`RowDivider`s. That full init takes every part at once (a leading mark, accessories and a ⋯
menu); shorter inits leave out what a row doesn't use. `.subtitleWarning(String?)` puts why
the object needs a look now ("High load") before the subtitle, as plain words in `attention`;
never a glyph or a pill. `.figures()` keeps accessories that are figures (a machine's
sparklines and agents) at the trailing edge, centred on a slightly taller row, in the touch
layout too; give each figure a fixed width so a list's figures line up in columns.
- Truncation: one line per cell; names cut at the end, ids, emails and paths in the middle;
  commands at the end (their start says what runs); numbers trailing with
  `monospacedDigit()`. Too narrow, the table scrolls sideways.
- Layout, one anatomy for every row of a list: on the Mac the title and subtitle, then the
  accessories on the title's line; in the touch layout the title has the whole width and the
  accessories end the subtitle's line, the subtitle wrapping in its column. The title wraps to
  a second line between its parts rather than cut (`NameText`), so one identity reads the
  same in every row; never middle-cut a name.
- A signed-out or empty row keeps the columns of the others: put its action where its usage
  would be, its state in the same last column.
  Don't repeat in the subtitle what an accessory says ("Hub login" beside a hub `ScopeTag`).
- Hover lights only rows that act (open or menu), in `Theme.hover`. Row actions go in the
  trailing menu; the row itself opens the object.

### Sparkline (`Sparkline.swift`)
`Sparkline(points:span:gap:tint:)`: a share over the last minutes as a bare line, as Activity
Monitor draws CPU history. A 1.25 pt stroke with round caps and joins; no fill, gradient, axes,
dots, box or background. Always a fixed 0–100 scale, so noise never reads as a spike; the
newest point at the trailing edge, `span` seconds across, and a gap longer than `gap` breaks
the line. `tint` is `Theme.secondary`, or `Theme.attention` while the share is a warning.
- Do: the figure it draws, in text, beside or under it (`Theme.figure` with
  `monospacedDigit()`); a line only once there are two points.
- Don't: a gauge, ring or bar meter for the same figure; colour for a calm value.

### DisclosureRow (`DisclosureRow.swift`)
`DisclosureRow(title:value:isExpanded:leading:content:)` (or without `leading`): a group's row
that opens in place, for facts and controls short enough to stay on the page. On the Mac its
chevron points right and turns down; on iOS it points down and turns up. Hover is
`Theme.hover`, as `DataRow`'s. At an iPhone's width the value goes under the title, as a
`DataRow`'s subtitle, and wraps; it is never cut to nothing.
- Do: a value that states the row's state now. Don't: several open at once on a long page.
- Don't: buttons in every row, cards for list items, more than one line per cell.

### KeyValueList (`KeyValueList.swift`)
`KeyValueList(keyWidth:) { KeyValueRow("Host id", id, mono: true, copyable: true) }`;
`KeyValueRow(key:) { view }` for a value that is not text. `DetailRow` is the wrapper.
- On the Mac the key is at the leading edge and the value at the trailing one, as System
  Settings, so a group's values share one trailing edge. In the touch layout the key goes
  above its value, which gets the whole width.
- Do: nouns as keys, `—` for unknown. Don't: editable settings here (`SettingRow`).

### Text that must not break
A path, branch, host or email in running text or a row's title goes in as `value.unbroken`: a
line breaks only after its "@", "." or "/" (an email only after its "@"), never at a hyphen
("trash-can-01") and never right after "~/": "Pushes \(branch.unbroken) from
\(path.unbroken)". A label with a name in it, where a name longer than a line would
otherwise be cut, is a `NameText`: the name moves whole to the next line, and only when it
is longer than a line breaks after a "-", "_", "@", "." or "/" in it, never before one
(`value.breakable`). So a name is never cut with "…" and never wraps ahead of its hyphen. `DataRow` titles and the removal's facts do it
themselves. A command wraps
the same way in mono, never cut. Only for display, never for copied or typed text.

### Request card (`RequestCard.swift`)
`RequestCard(request:fleet:)` answers an approval or a question in place. Its parts draw any
card of the kind, with fixture data in the gallery: `RequestCardHeader(question:step:more:age:)`
(the glyph in `attention`, the kind in plain text), `RequestAnswers { Deny; Allow }` (full
width on iOS, at the trailing edge on the Mac, laid out first so they stay inside the card),
and `.requestCard()` (the plain group: no coloured border).

### EmptyState and Callout (`Callout.swift`)
`EmptyState(symbol:title:message:action:)`: what would be here, how it gets here, one action.
`Callout(tone:title:message:actions:)` or `Callout(.info, title:, message:)`: inline, above
what it concerns, on a plain group with its tone only in its glyph.
- Don't: illustrations, jokes, stacked callouts, a callout for help text.

### FormField and TextInput (`FormField.swift`)
`FormField(label:help:error:optional:) { TextInput(placeholder:text:mono:lines:secure:) }`.
A Mac text field: 6 pt corners, `Theme.field` ground, `strokeStrong` border. The error
replaces the help and turns the border red; focus rings in the accent.
- Do: noun labels, help that says the format, errors that say how to fix.
- Don't: placeholder as the only label. Wrappers: `Field`, `InputBox`.

### Page header (`PageHeader.swift`, `HeaderButton.swift`)
`PageHeader(title:status:shortStatus:state:icon:switcher:actions:)`. Title, live status, then
the actions: `PaneButton`s (one `prominent`), `HeaderButton`s for icon controls. All controls
are `HeaderControl.height`; below 480 pt they collapse to icons. On the iPhone every page adds
with a toolbar `+`; the labelled button ("Add machine") is the Mac's. In the touch layout a long
title wraps to a second line, no more, and the status goes under it, never beside a cut
title. An object's page on the iPhone (a session) has its title inline in the navigation bar.

### Menus (`MoreMenu.swift`)
`MoreMenu(help:) { items }`: the ⋯ of an object's other actions: open and edit first, copy,
`Divider()`, then destructive items with `role: .destructive`, ending in "…", naming the scope
when the object could live in more than one place ("Remove from hub…").
`ValueMenu(title:selection:label:) { Text(…).tag(…) }` for a filter, sort or period.

### DestructiveConfirmation (`DestructiveConfirmation.swift`)
```swift
@State private var removal: DestructiveAction?
…
removal = DestructiveAction(
    verb: "Remove", object: "Claude login", identity: login.title,
    scope: .hub(hubName),                  // or .machine(name), .allMachines, .device
    consequences: ["Sessions using it move to the hub’s other logins."],
    recovery: nil,                         // nil: cannot be undone
    irreversible: "The sign-in is deleted. To use \(login.title) again, someone has to sign in to Claude again.") {
    await remove()                         // nil when done, else the refusal to show
}
…
.destructiveConfirmation($removal)
```
Write consequences in the user's words: what they lose and what they would have to do again,
never how herder does it (no proxies, tokens, files or ids). `detail` is a quiet second name
under the identity, only when it is needed to tell two namesakes apart (a label when two logins
share an email); never a file name. The sheet says each fact once: the question names only
what is removed ("Remove this Claude login?") with the consequences under it; two facts, the
thing by its name and "Where" (the scope's glyph and its reach, "Every machine on hub studio"),
every value drawn alike, in one layout whatever their length (a name in the reach moves whole
to the next line, and breaks at its hyphens only when it is longer than a line); then a line with a red glyph,
"This can't be undone." and what is lost for good (`irreversible` in the user's words, what
they would have to do again, without naming the thing again; else "herder can't bring it back
once it's gone"), or "Can be undone." and the `recovery`.
When `needsTyping` (fleet-wide or irreversible) the user types the identity; until it matches
the red button waits with a readable red label, then turns solid. Escape cancels; Return never
removes. The red button names the scope again ("Remove from trash-can-01"); where a long name
would cut it, it is only the verb ("Remove"), since a button label never truncates. A refusal is
shown in the sheet. On the Mac it is a sheet on the window, its facts key and value on a line,
Cancel and the red button at the trailing edge. On iOS it is a sheet from the bottom edge with
its grabber: each fact's key above its value, then the red button and Cancel full width, the
red one on top. Removals that must first pick a machine pick it in a plain chooser, then
open this for that one machine (see `ProvidersView.confirmRemoval`).

## Screenshot tests

Render a screen with `NSHostingView` in a borderless window (text fields and menus are
AppKit's, which `ImageRenderer` leaves out), once per appearance: `.environment(\.colorScheme,
…)` plus `.environment(\.forcedColorScheme, nil)`, as sheets otherwise force dark. For an
iPhone shot drawn on the Mac, set the iPhone's width and `.environment(\.touchLayout, true)`,
so views with a touch variant (`FlowProgress`, `DataRow`, `KeyValueRow`, `PageHeader`,
`DestructiveConfirmation`) draw it. The iPhone shot keeps the Mac's type sizes, which are
smaller than iOS's, so it is a check of layout, not of Dynamic Type. `DesignGalleryScreenshotTests` is the
pattern.

## Linux (GTK)

The Linux app (`linux/`) builds the same screens from the same components, in libadwaita's own
terms rather than as a copy of the Mac: where the Mac draws System Settings, GNOME draws
libadwaita's boxed lists. `linux/src/theme.rs` keeps libadwaita's stock palette and leaves the
accent to the user's system; its `@herder_<role>` tokens (for what libadwaita has no class for)
take the same stock values in each style. `linux/src/design.rs` builds the components and
`linux/src/style.css` styles only what libadwaita has no class for, as `ds-` classes:

| Apple | Linux (`design.rs`) | libadwaita |
|---|---|---|
| `SettingsGroup`, `SectionHeader` with an action | `group(title, action)` | `AdwPreferencesGroup` with a header suffix |
| `DataRow` (`leading`, accessories, `open`) | `data_row(title, subtitle, prefix, suffixes, opens)`, `mark(icon, initial)` | `AdwActionRow`, `.boxed-list` |
| `MoreMenu` | `row_menu(items, removal)` | a flat `GtkMenuButton` |
| `.buttonStyle(.primary / .secondary / .ghost / .dangerSolid)` | `button(label, Kind)` (`Primary`, `Secondary`, `Ghost`, `DangerSolid`) | `.suggested-action`, plain, `.flat`, `.destructive-action` |
| `.danger` ("Remove…"), a waiting `.dangerSolid` | `Kind::Danger` | a plain button with only its label in `.error`; never a red class on the button, which libadwaita would tint |
| `IconButton` | `icon_button(icon, tooltip)` | `.flat` |
| `Badge`, `ScopeTag` | `badge(text, icon, Tone)`, `scope_tag(&Scope)` (`Hub`, `AllMachines`, `Machine`, `Device`) | `ds-badge` |
| `Badge(dot:)` | `status(text, Tone)` | `ds-dot`, `ds-status` |
| `UsageBar` | `usage(percent)` | `ds-track`, `ds-fill` |
| `Callout` | `callout(Tone, title, message, actions)` | `.card` + `ds-callout` |
| `Theme.heading`, `secondary`, `mono` | — | `.title-4`, `.heading`, `.dim-label`, `.monospace`, `.numeric` |
| `TextInput`, `FormField` | — | `AdwEntryRow` (`AdwPasswordEntryRow` for a secret) in a `.boxed-list` or group |
| Facts as key and value | — | `AdwActionRow` with a `.dim-label` suffix label, in a `.boxed-list` |
| `DestructiveAction`, `.destructiveConfirmation` | `DestructiveAction`, `confirm_destructive(parent, &action, perform)` | an `AdwDialog`: facts in a boxed list, the name in an `AdwEntryRow` |

`herder-gtk --design-gallery` opens the Linux gallery, the same four screens in an
`AdwNavigationSplitView`; `cargo test -p herder-gtk design_gallery_screenshots -- --ignored`
(with a display, such as broadway) writes them in dark and light to
`docs/screenshots/ds-1/linux-{providers,removal,session,machines}-{dark,light}.png`. A Linux
screen moves onto these the same way a Swift one does (the checklist below);
`docs/screens.toml` maps each screen's Swift view to its Linux item.

## Migrating a screen

1. Replace literal colours, fonts, paddings and radii with tokens (`Theme.*`, `Space.*`,
   `Radius.*`). No `Color(red:…)`, no `.font(.system(size:))`, no `cornerRadius: 7`.
2. Pick the one primary action. Make it `.primary`; demote the rest to `.secondary`, `.ghost`
   or a `MoreMenu`.
3. Replace hand-drawn buttons, chips and pills with `Button` + `HerderButtonStyle`,
   `IconButton`, `Badge`. Delete the screen's private button and badge structs. Tinted boxes
   become plain groups with a coloured glyph.
4. Headings become `SectionHeader` with counts; drop uppercase and subtitles.
5. Lists of four or more of one kind become a `SortableTable`; short mixed lists become
   `DataRow`s in a `SettingsGroup`. Row actions go in the trailing menu. Set truncation for id
   and email columns.
6. Anything that exists in more than one place gets a `ScopeTag`.
7. Replace every removal's `confirmationDialog` or `alert` with `DestructiveAction` +
   `.destructiveConfirmation`. State the object, scope, consequences and recovery.
8. Empty lists get an `EmptyState` with the one action that fills them; inline problems get a
   `Callout` with the fix.
9. Forms use `FormField` + `TextInput`; errors go in the field, not in an alert.
10. Move ids and rarely needed facts behind disclosure: `AboutSection` / `KeyValueList`.
11. Do the same on Linux with `design.rs` and libadwaita's widgets (or mark the screen's
    `linux` entry in `docs/screens.toml` as a todo, per AGENTS.md).
12. Check light and dark, Mac and iPhone widths (a screenshot test in your PR), VoiceOver
    labels on icon-only controls, and 44 pt hit areas on iOS.
