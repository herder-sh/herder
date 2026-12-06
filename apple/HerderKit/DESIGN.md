# herder design system (Apple apps)

The tokens and components every macOS and iOS screen is built from. The code is in
`Sources/HerderKit/Design/`; `DesignGallery` draws everything on one page, and
`DesignGalleryScreenshotTests` renders it in light and dark at a Mac's and an iPhone's width
(`design-gallery-{mac,iphone}-{light,dark}.png` in the `herderkit-screenshots` artifact).

A screen draws nothing by hand that a component here already draws. If you need something
that is not here, add it here first, with its doc comment and a gallery sample, in its own PR.

## Principles

1. **Calm by default.** Neutral greys, 1 pt borders, no shadows on the page, no gradients,
   no decorative cards. A screen uses colour only to mean something.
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
9. **Native first.** System font, SF Symbols, native `Menu`, `Picker`, `Toggle`, sheets and
   keyboard shortcuts; 44 pt hit areas on iOS (`hitTarget()`), denser controls on the Mac.

## Tokens (`Theme.swift`)

### Colour roles

Every role has a light and a dark value (`Color(light:dark:)`). No view uses a literal colour.

| Role | Tokens | Use |
|---|---|---|
| Surfaces | `canvas` < `pane` < `card`; `sheet` < `cardInSheet`; `raised` | Paint the layer with `.layer(_:)` / `.ground`, a card with `.card` or `surface()`. `raised` is hover, selection, neutral badge and code fills. |
| Borders | `stroke`, `strokeStrong` | 1 pt. `stroke` for cards, rows, hairlines; `strokeStrong` for secondary buttons and fields. |
| Text | `text`, `secondary`, `tertiary` | Titles and values; descriptions and labels; meta, hints, column titles. |
| Accent | `accent`, `onAccent`, `accentSubtle`, `accentBorder` | The one interactive colour: primary buttons, links, add rows, focus, a selected choice, info callouts. Nothing that is not clickable or selected is blue, except info. |
| Status | `attention` (+ `Subtle`, `Border`), `success` (+ `Subtle`, `Border`), `failure`, `running`, `waiting`, `idle`, `merged`, `limit`, `link`, `child` | `attention` is needs you, and warnings. `failure` is a state (error, offline); `danger` is an action. |
| Danger | `danger`, `dangerSubtle`, `dangerBorder`, `dangerStrong` | Danger button label, destructive menu items; danger callout fill and border; the solid button that carries out a removal. |
| Chat | `bubble`, `onBubble`, `onBubbleCode` | The user's messages. |

`Tone` maps a meaning to its colours (`foreground`, `fill`, `border`, `symbol`): `.neutral`,
`.info`, `.success`, `.warning`, `.danger`, `.custom(Color)`. `Urgency.tone` maps a state.

### Type

| Token | Mac | iOS | Use |
|---|---|---|---|
| `Theme.page` | 20 semibold | title 2 semibold | A page's title |
| `Theme.heading` | 15 semibold | headline | A sheet's, an empty state's, a confirmation's title |
| `Theme.title` | 13 semibold | subheadline semibold | Section header, row title |
| `Theme.label` | 13 medium | subheadline medium | Form label, key, button |
| `Theme.body` | 13 | subheadline | Body text, values |
| `Theme.meta` | 11.5 | footnote | Times, counts, hints, a row's second line |
| `Theme.caption` | 11 medium | caption medium | Badges, column titles |
| `Theme.mono`, `monoSmall` | footnote / caption mono | same | Ids, versions, paths, code only |

Sentence case everywhere: titles, buttons, section headers. Never all caps.

### Space, radius, height, motion

- **Space** (`Space.p4` … `p48`): multiples of 4 pt. `p2` and `p6` only between an icon and
  its label. Page margins: `Theme.margin` (24 Mac, 16 iOS); cells: `Theme.cellPadding` (12).
- **Radius**: `xs` 4 badges · `sm` 6 small buttons, menu rows · `md` 8 buttons, fields,
  callouts · `lg` 10 cards, groups, empty states · `xl` 14 sheets, popovers. A shape inside
  another takes the next size down.
- **Elevation**: a surface is `surface()`: fill plus a 1 pt border. Only what floats over the
  page (toast, drag preview) adds `floating()`, the one shadow.
- **Control heights** (`ControlHeight`, by `controlSize`): sm 24 / md 32 / lg 40 on the Mac;
  30 / 36 / 48 on iOS. `HeaderControl.height` is md.
- **Motion**: `Motion.quick` (hover, press), `.standard` (disclosure, sort), `.emphasis`
  (something arriving). Nothing loops but the running glyph.

## Components

Each has a doc comment in its file saying when to use it. Do / don't in short:

### Button (`Buttons.swift`)
`Button(…).buttonStyle(.primary | .secondary | .ghost | .danger | .dangerSolid)`, sized with
`.controlSize(.small)` (sm) or the default (md), `.large` for full width (give the label
`.frame(maxWidth: .infinity)`).
- Do: one `.primary` per view; verbs in title case for actions ("Add Account"); "…" when it
  opens something that asks more.
- Do: `.danger` to *open* a removal; `.dangerSolid` only inside `DestructiveConfirmation`.
- Don't: colour a button by hand, or put two primaries side by side.
- Wrappers kept for existing code: `PaneButton` (header, md), `PillButton` (sm),
  `SettingsButton`, `DangerButton`, `WideButton`, `ActionButton` (async, lg).

### IconButton (`Buttons.swift`)
`IconButton(symbol:help:shortcut:bordered:role:action:)`. `help` is the tooltip and the
VoiceOver label. Ghost by default; `bordered` alone on a card. `IconButtonStyle` gives a `Menu`
or `ShareLink` the same look.
- Don't: an icon button for an action whose icon is not universally understood; label it.

### Badge and ScopeTag (`Badge.swift`)
`Badge(_:symbol:tone:dot:)`; `dot: true` makes it a status chip (coloured dot, neutral text).
`ScopeTag(Scope)` with `Scope.hub(name)`, `.allMachines`, `.machine(name)`, `.device`; `Scope`
also gives `place`, `reach` and `isFleetWide` for sentences.
- Do: one or two words; a `ScopeTag` on anything that exists in more than one place.
- Don't: a badge for a default, a badge as a button, a sentence in a badge.
- Wrappers: `StatusChip`, `Chip`, `Pill`.

### SectionHeader (`SectionHeader.swift`)
`SectionHeader(title:count:tint:trailing:)` or `SectionHeader("Accounts", count: 3)`.
- Do: sentence case, a count, at most one small trailing action or a `MoreMenu`.
- Don't: uppercase eyebrow text, subtitles, full-width bands. `SectionHeading` is the quiet
  wrapper for sidebars and sheets.

### Data table and rows (`SortableTable.swift`)
`SortableTable(id, rows:, sortedBy:, columns:, open:, menu:)` with `SortableColumn(title,
width:, alignment:, truncation:, value:, cell:)`. `DataRow(title:subtitle:titleTruncation:
open:leading:accessories:menu:)` for short lists of objects, in a `SettingsGroup` with
`RowDivider`s. That full init takes every part at once (a leading mark, accessories and a ⋯
menu); shorter inits leave out what a row doesn't use.
- Truncation: one line per cell; names cut at the end, ids, emails and paths in the middle;
  numbers trailing with `monospacedDigit()`. Too narrow, the table scrolls sideways.
- Hover lights only rows that act (open or menu). Row actions go in the trailing menu; the
  row itself opens the object.
- Don't: buttons in every row, cards for list items, more than one line per cell.

### KeyValueList (`KeyValueList.swift`)
`KeyValueList(keyWidth:) { KeyValueRow("Host id", id, mono: true, copyable: true) }`;
`KeyValueRow(key:) { view }` for a value that is not text. `DetailRow` is the wrapper.
- Do: nouns as keys, `—` for unknown. Don't: editable settings here (`SettingRow`).

### EmptyState and Callout (`Callout.swift`)
`EmptyState(symbol:title:message:action:)`: what would be here, how it gets here, one action.
`Callout(tone:title:message:actions:)` or `Callout(.info, title:, message:)`: inline, above
what it concerns.
- Don't: illustrations, jokes, stacked callouts, a callout for help text.

### FormField and TextInput (`FormField.swift`)
`FormField(label:help:error:optional:) { TextInput(placeholder:text:mono:lines:secure:) }`.
The error replaces the help and turns the field's border red; focus rings in the accent.
- Do: noun labels, help that says the format, errors that say how to fix.
- Don't: placeholder as the only label. Wrappers: `Field`, `InputBox`.

### Page header (`PageHeader.swift`, `HeaderButton.swift`)
`PageHeader(title:status:shortStatus:state:icon:switcher:actions:)`. Title, live status, then
the actions: `PaneButton`s (one `prominent`), `HeaderButton`s for icon controls. All controls
are `HeaderControl.height`; below 480 pt they collapse to icons.

### Menus (`MoreMenu.swift`)
`MoreMenu(help:) { items }`: the ⋯ of an object's other actions: open and edit first, copy,
`Divider()`, then destructive items with `role: .destructive`, ending in "…", naming the scope
when the object could live in more than one place ("Remove from Hub…").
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
share an email); never a file name. The sheet states the object and its `ScopeTag`, "Where" and "Reaches" (neutral, so any verb reads right), what is
lost, and an info ("Can be undone") or danger ("This can't be undone") callout. The danger
callout says what is lost for good: `irreversible` when the screen can say it in the user's
words (what they would have to do again), else "herder can't bring X back once it's gone". When
`needsTyping` (fleet-wide or irreversible) the user types the identity. Escape cancels; Return
never removes. The red button names the scope again ("Remove from trash-can-01"). A refusal is
shown in the sheet. Removals that must first pick a machine pick it in a plain chooser, then
open this for that one machine (see `ProvidersView.confirmRemoval`).

## Screenshot tests

Render a screen with `NSHostingView` in a borderless window (text fields and menus are
AppKit's, which `ImageRenderer` leaves out), once per appearance: `.environment(\.colorScheme,
…)` plus `.environment(\.forcedColorScheme, nil)`, as sheets otherwise force dark. For an
iPhone shot drawn on the Mac, set the iPhone's width and `.environment(\.touchLayout, true)`,
so views with a touch variant (`FlowProgress`) draw it. `DesignGalleryScreenshotTests` is the
pattern.

## Linux (GTK)

The Linux app (`linux/`) uses the same tokens and components, so a screen looks and reads the
same on all three. `linux/src/theme.rs` holds the colour roles with the same light and dark hex
values as `Theme.swift` (as `@herder_<role>`; the accent is `herder_primary`, failure
`herder_error`, the text levels `text`, `text_secondary`, `text_muted`). `linux/src/style.css`
holds the type, spacing, radii and component rules as `ds-` classes, and `linux/src/design.rs`
builds the components:

| Apple | Linux (`design.rs`) | Classes |
|---|---|---|
| `Theme.page` … `caption`, `mono` | — | `ds-page`, `ds-heading`, `ds-title`, `ds-label`, `ds-body`, `ds-meta`, `ds-caption`, `ds-mono`; `ds-secondary` |
| `surface()` | `group` | `ds-surface`, `ds-hairline`, `ds-canvas` |
| `.buttonStyle(.primary …)`, `controlSize` | `button(label, Kind, Size)` | `ds-button` + `primary`/`secondary`/`ghost`/`danger`/`danger-solid`, `ds-sm`/`ds-lg` |
| `IconButton` | `icon_button(icon, tooltip)` | `ds-icon` |
| `Badge`, `dot` | `badge(text, icon, Tone)`, `status_chip(text, Tone)` | `ds-badge` + tone, `ds-dot` |
| `Scope`, `ScopeTag` | `Scope`, `scope_tag(&Scope)` | `ds-badge` (`info` when fleet-wide) |
| `SectionHeader` | `section_header(title, count)` | `ds-title`, `ds-count` |
| `DataRow`, `SettingsGroup` | `data_row(title, subtitle, accessories)`, `group(rows)` | `ds-row` |
| `KeyValueList` | `key_values(rows)` | — |
| `Callout` | `callout(Tone, title, message, actions)` | `ds-callout` + tone |
| `EmptyState` | `empty_state(icon, title, message, action)` | `ds-empty-icon` |
| `FormField`, `TextInput` | `form_field(label, help, error, entry)`, `input(…)` | `ds-input`, `ds-invalid`, `ds-field-error` |
| `DestructiveAction`, `.destructiveConfirmation` | `DestructiveAction`, `confirm_destructive(parent, &action, perform)` | an `adw::Dialog` with the same content |

`herder-gtk --design-gallery` opens the Linux gallery; `cargo test -p herder-gtk
design_gallery_screenshots -- --ignored` (with a display, such as broadway) writes it in dark
and light to `docs/screenshots/ds-1/`. A Linux screen moves onto these the same way a Swift one
does (the checklist below); `docs/screens.toml` maps each screen's Swift view to its Linux item.

## Migrating a screen

1. Replace literal colours, fonts, paddings and radii with tokens (`Theme.*`, `Space.*`,
   `Radius.*`). No `Color(red:…)`, no `.font(.system(size:))`, no `cornerRadius: 7`.
2. Pick the one primary action. Make it `.primary`; demote the rest to `.secondary`, `.ghost`
   or a `MoreMenu`.
3. Replace hand-drawn buttons, chips and pills with `Button` + `HerderButtonStyle`,
   `IconButton`, `Badge`. Delete the screen's private button and badge structs.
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
11. Do the same on Linux with `design.rs` and the `ds-` classes (or mark the screen's
    `linux` entry in `docs/screens.toml` as a todo, per AGENTS.md).
12. Check light and dark, Mac and iPhone widths (a screenshot test in your PR), VoiceOver
    labels on icon-only controls, and 44 pt hit areas on iOS.
