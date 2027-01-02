import SwiftUI

#if os(iOS)
import UIKit
#else
import AppKit
#endif

/// herder's design tokens: colour roles, type, layout. Every view takes its colours, fonts,
/// spacing, radii and motion from here (`Theme`, `Space`, `Radius`, `Motion`, `ControlHeight`);
/// none uses a literal. `apple/HerderKit/DESIGN.md` says when to use each, and
/// `DesignGallery` draws real screens with them.
///
/// The look is the Mac's own, as System Settings draws it: a plain window, grouped rows in
/// rounded boxes a step off it, hairline separators, three text levels, the system blue for the
/// one default action, links and focus, and colour otherwise spent only on meaning (needs you,
/// success, danger), as a small dot or glyph beside a word, never as a tinted box. Each role has
/// a light and a dark value.
enum Theme {
    // MARK: Surfaces, lowest first. Views paint the layer they are on with `.ground` and a card
    // on it with `.card` (`Layer`), rather than these. Grouped as iOS and macOS draw it: white
    // groups on a grey window in light, lighter groups on a near-black one in dark.

    /// The window: under a page, a session and the empty detail pane.
    static let canvas = Color(light: 0xF2F2F7, dark: 0x161616)
    /// The sidebar and a list pane, one step from the window beside them.
    static let pane = Color(light: 0xE8E8ED, dark: 0x1C1C1C)
    /// A group of rows, a table's box, the composer: on the window or a pane.
    static let card = Color(light: 0xFFFFFF, dark: 0x262626)
    /// A sheet and a popover.
    static let sheet = Color(light: 0xF2F2F7, dark: 0x2A2A2A)
    /// A group of rows inside a sheet.
    static let cardInSheet = Color(light: 0xFFFFFF, dark: 0x313131)
    /// A neutral fill above any group: a badge's ground, a code block, a monogram's disc.
    static let raised = Color(light: 0xE5E5EA, dark: 0x2E2E2E)
    /// A row under the pointer, in every list and table alike: white at 5% over its layer.
    static let hover = Color(light: 0xF2F2F7, darkWhite: 0.05)
    /// A selected row, tab or segment: white at 9% over its layer. Grey, never blue.
    static let selected = Color(light: 0xE5E5EA, darkWhite: 0.09)
    /// A push button's face: a secondary button, a bordered icon button.
    static let control = Color(light: 0xFFFFFF, dark: 0x3A3A3A)
    /// A text field's ground.
    static let field = Color(light: 0xFFFFFF, dark: 0x1F1F1F)

    // MARK: Borders. One point wide, always.

    /// A group's edge and the separators between its rows; where two equal layers meet.
    static let stroke = Color(light: 0xE5E5EA, darkWhite: 0.08)
    /// A border that must read on its own: a push button's, a text field's.
    static let strokeStrong = Color(light: 0xD4D4D4, darkWhite: 0.14)

    // MARK: Text, three levels.

    /// Titles, values, what the user reads first.
    static let text = Color(light: 0x1D1D1F, dark: 0xF2F2F2)
    /// Descriptions, a row's second line, values beside their labels.
    static let secondary = Color(light: 0x6E6E73, dark: 0x9A9A9A)
    /// Meta: times, counts, hints, placeholders, column headers.
    static let tertiary = Color(light: 0x8E8E93, dark: 0x808080)

    // MARK: Accent: the system blue.

    /// The default button's fill (one per view), links, focus, a selected choice, a switch that
    /// is on. Nothing that is not clickable or selected is blue.
    static let accent = Color(light: 0x007AFF, dark: 0x0A84FF)
    /// Text and icons on `accent`.
    static let onAccent = Color.white
    /// The fill of a selected choice.
    static let accentSubtle = Color(light: 0xE8F1FE, dark: 0x1B2A3D)
    /// The border of a selected choice.
    static let accentBorder = Color(light: 0x99C2FF, dark: 0x2F5A8C)

    // MARK: Status. A glyph beside a word, never colour alone and never a tinted box
    // (`StatusGlyph`, `Badge`). Needs you is the one coloured state, and failed the one red:
    // everything else (working, waiting, done, idle, offline) is a neutral glyph.

    /// Needs you: approvals, questions, anything waiting on the user, and a warning's glyph.
    static let attention = Color(light: 0xB35C00, dark: 0xFF9F0A)
    /// Done, passing, connected: a neutral checkmark, as only what needs a person is coloured.
    static let success = secondary
    /// Work that stopped until a person acts: a failed turn, a failing check, a closed PR. A
    /// state, not an action. Never an offline machine or a routine notice, which are neutral.
    static let failure = Color(light: 0xD70015, dark: 0xFF453A)
    /// Working: a grey spinner.
    static let running = secondary
    /// Waiting for something that clears itself (a queue, a usage limit), and idle, offline
    /// and connecting.
    static let waiting = secondary
    static let idle = tertiary
    /// A merged PR, a plan limit running low, a child session's mark: neutral, as none needs
    /// an answer; their glyph and word tell them apart.
    static let merged = secondary
    static let limit = secondary
    static let child = secondary
    /// Links in prose.
    static let link = accent

    // MARK: Danger: what removes, forgets or cannot be undone, and nothing else.

    /// A danger button's label, a destructive menu item, an irreversible removal's glyph.
    static let danger = Color(light: 0xD70015, dark: 0xFF453A)
    /// The fill of the one button that carries out a removal, once its name is typed.
    static let dangerStrong = Color(light: 0xD70015, dark: 0xE5372C)

    // MARK: Chat.

    /// The user's own messages.
    static let bubble = Color(light: 0xE9E9EB, dark: 0x2C2C2E)
    static let onBubble = Color(light: 0x1D1D1F, dark: 0xECECEC)
    /// The ground of inline code in a bubble.
    static let onBubbleCode = onBubble.opacity(0.1)

    /// A switch that is off: a clearly visible track under its white knob. On, it is `accent`.
    static let switchOff = Color(light: 0xE3E3E3, dark: 0x3A3A3A)
    /// A monogram's disc and letters: a person's initials (`Avatar`), a project's initial
    /// when it has no picture of its own (`ProjectIcon`), the personal agent's mark. Neutral
    /// for everyone, so colour stays for state.
    /// A step above any card, a sheet's too, so the disc reads on every layer.
    static let monogram = Color(light: 0xE5E5EA, dark: 0x3A3A3A)
    static let onMonogram = Color(light: 0x6E6E73, dark: 0xF2F2F2)
    /// An initial on a light background its project chose, in both appearances.
    static let onLightTile = Color(rgb: 0x1A1A1A)
    /// Each provider's brand colour (`ProviderMark`), tuned to read on both themes; the
    /// monochrome brands get a neutral of their own so they still tell apart.
    static let providers: [String: Color] = [
        "claude": Color(light: 0xC15F3C, dark: 0xD97757),
        "codex": Color(light: 0x0D8A6B, dark: 0x10A37F),
        "gemini": Color(light: 0x2F6FD6, dark: 0x5B9BF0),
        "cursor": Color(light: 0x26251E, dark: 0xEDECEC),
        "grok": Color(light: 0x4A4F57, dark: 0xB8BEC8),
        "opencode": Color(light: 0x3A3A3A, dark: 0xCFCECD),
    ]
    /// The splash wordmark's bands, top to bottom, as the site's gradient stops fall.
    static let wordmark: [Color] = [0xBB9AF7, 0x7AA2F7, 0x7DCFFF, 0x9ECE6A, 0xE0AF68].map { Color(rgb: $0) }

    // MARK: Type. The Mac uses the scale's point sizes; iOS the Dynamic Type styles nearest them.

    #if os(macOS)
    /// A page's title, in its toolbar.
    static let page = Font.system(size: 15, weight: .bold)
    /// A sheet's title, an empty state's, a confirmation's.
    static let heading = Font.system(size: 13, weight: .bold)
    /// A section header over a group of rows.
    static let title = Font.system(size: 13, weight: .semibold)
    /// A row's title, a form field's label.
    static let label = Font.system(size: 13, weight: .medium)
    /// Body text and values.
    static let body = Font.system(size: 13)
    /// Times, counts, hints, a row's second line.
    static let meta = Font.system(size: 11)
    /// A badge, a table's column titles.
    static let caption = Font.system(size: 11)
    /// The small figure under a sparkline ("CPU 34%"), a count's word under it ("agents").
    static let figure = Font.system(size: 10)
    #else
    static let page = Font.title2.weight(.bold)
    static let heading = Font.headline
    static let title = Font.headline
    static let label = Font.body
    static let body = Font.body
    static let meta = Font.footnote
    static let caption = Font.caption
    static let figure = Font.caption2
    #endif

    /// Monospace is only for versions, branches, ids, paths and code.
    static let mono = Font.system(.footnote, design: .monospaced)
    static let monoSmall = Font.system(.caption, design: .monospaced)

    // MARK: Layout.

    /// The layout grid every page follows. A page's header and content start `margin` from its
    /// edges (`paneMargin` in a list pane beside a session; `pageMargin` reads the one in use),
    /// its content at most `pageWidth` wide from the leading edge, so it lines up with the title.
    #if os(macOS)
    static let margin: CGFloat = Space.p24
    #else
    static let margin: CGFloat = Space.p16
    #endif
    static let paneMargin: CGFloat = Space.p16
    static let pageWidth: CGFloat = 920
    /// A settings page's column (`DetailPage`), centred in the room beside its index, as
    /// System Settings centres its panes.
    static let settingsWidth: CGFloat = 680
    /// A page header's height, the sidebar's top bar's on the Mac, so their lines meet.
    static let headerHeight: CGFloat = 52
    /// A section heading's line (Today, Accounts), over its rows.
    static let sectionHeight: CGFloat = 32
    /// A row of one line, and a row with a second line under its title. iOS rows grow from them
    /// with Dynamic Type.
    #if os(macOS)
    static let rowHeight: CGFloat = 36
    static let tallRowHeight: CGFloat = 52
    #else
    static let rowHeight: CGFloat = 44
    static let tallRowHeight: CGFloat = 60
    #endif
    /// A cell's inset from its column's edge, in tables and grouped rows alike.
    static let cellPadding: CGFloat = Space.p12
}

/// The spacing scale: multiples of 4 pt, named by their value. `p2` and `p6` are for the gap
/// between an icon and its label only.
enum Space {
    static let p2: CGFloat = 2
    static let p4: CGFloat = 4
    static let p6: CGFloat = 6
    static let p8: CGFloat = 8
    static let p12: CGFloat = 12
    static let p16: CGFloat = 16
    static let p20: CGFloat = 20
    static let p24: CGFloat = 24
    static let p32: CGFloat = 32
    static let p40: CGFloat = 40
    static let p48: CGFloat = 48
}

/// Corner radii, by what they round. A shape inside another takes the next size down.
enum Radius {
    /// A badge, a keyboard key, a small button's inner mark.
    static let xs: CGFloat = 4
    /// A small button, a menu row, a hovered table row.
    static let sm: CGFloat = 6
    /// A button, a text field, a callout.
    static let md: CGFloat = 8
    /// A card, a settings group, a table's box, an empty state.
    static let lg: CGFloat = 10
    /// A sheet's own corners, a popover.
    static let xl: CGFloat = 14
}

/// Motion: short and functional.
enum Motion {
    /// Hover and press: a fill fading in.
    static let quick = Animation.easeOut(duration: 0.12)
    /// A disclosure opening, a row appearing, a sort.
    static let standard = Animation.easeInOut(duration: 0.2)
    /// Something arriving that should be noticed: a callout, a sheet's step.
    static let emphasis = Animation.spring(duration: 0.35, bounce: 0.12)
    /// A card sliding to its new place on a board, and the cards around it closing and opening
    /// the gap: a spring that settles without overshooting.
    static let move = Animation.spring(response: 0.35, dampingFraction: 0.9)
    /// What a move becomes under Reduce Motion: the card fades out of its old place and into
    /// its new one.
    static let crossfade = Animation.easeInOut(duration: 0.25)

    /// `move`, or `crossfade` under Reduce Motion.
    static func move(reduceMotion: Bool) -> Animation { reduceMotion ? crossfade : move }
}

/// The heights of buttons and fields, by `controlSize`: `.small` (sm) inside rows, cards and
/// section headers, `.regular` (md) in page headers, forms and sheets, `.large` (lg) for the
/// full-width buttons of a sheet's footer on iOS and of request cards.
enum ControlHeight {
    #if os(macOS)
    static let sm: CGFloat = 22
    static let md: CGFloat = 28
    static let lg: CGFloat = 32
    #else
    static let sm: CGFloat = 30
    static let md: CGFloat = 36
    static let lg: CGFloat = 48
    #endif

    static func of(_ size: ControlSize) -> CGFloat {
        switch size {
        case .mini, .small: sm
        case .large, .extraLarge: lg
        default: md
        }
    }
}

/// The meaning a badge, a callout or a status carries: the colour of its dot or glyph, and the
/// glyph. Text stays neutral; a tone never fills a box.
enum Tone: Hashable {
    case neutral, info, success, warning, danger
    /// A colour of its own, for a status the tones do not cover (merged, a child session).
    case custom(Color)

    /// Its dot's and glyph's colour.
    var foreground: Color {
        switch self {
        case .neutral: Theme.secondary
        case .info: Theme.accent
        case .success: Theme.success
        case .warning: Theme.attention
        case .danger: Theme.danger
        case .custom(let color): color
        }
    }

    /// The SF Symbol a callout of this tone leads with: line glyphs, never a triangle. A
    /// warning's callout draws the needs-you dot in its place (`Callout`).
    var symbol: String {
        switch self {
        case .neutral, .info, .custom: "info.circle"
        case .success: "checkmark.circle"
        case .warning, .danger: "exclamationmark.circle"
        }
    }
}

/// The layer a view sits on: the canvas, a pane or a sheet. `layer(_:)` paints its ground and
/// sets it for what it holds, so a card picks its colour from its container.
enum Layer {
    case canvas, pane, sheet

    var ground: Color {
        switch self {
        case .canvas: Theme.canvas
        case .pane: Theme.pane
        case .sheet: Theme.sheet
        }
    }

    var card: Color { self == .sheet ? Theme.cardInSheet : Theme.card }
}

/// The ground of the layer in use, as a fill (`.ground`).
struct GroundStyle: ShapeStyle {
    func resolve(in environment: EnvironmentValues) -> Color { environment.layer.ground }
}

/// A card's fill on the layer in use (`.card`).
struct CardStyle: ShapeStyle {
    func resolve(in environment: EnvironmentValues) -> Color { environment.layer.card }
}

extension ShapeStyle where Self == GroundStyle {
    static var ground: GroundStyle { GroundStyle() }
}

extension ShapeStyle where Self == CardStyle {
    static var card: CardStyle { CardStyle() }
}

extension View {
    /// Puts this on `layer`: paints its ground behind it and sets it for the cards inside. A
    /// sheet on iOS sets it as its presentation's background too, over the system's glass.
    func layer(_ layer: Layer) -> some View {
        environment(\.layer, layer).background(layer.ground)
    }

    /// A surface: the card fill of the layer in use (or `fill`) inside a 1 pt `border`, rounded
    /// to `radius`: a group of rows, one step off the window. Elevation in herder is this step,
    /// not a shadow; only what floats over the page (a sheet, a popover, a toast) adds
    /// `floating()`.
    func surface(radius: CGFloat = Radius.lg, border: Color = Theme.stroke) -> some View {
        surface(radius: radius, fill: CardStyle(), border: border)
    }

    /// A surface filled with `fill` rather than the layer's card colour.
    func surface<S: ShapeStyle>(radius: CGFloat = Radius.lg, fill: S, border: Color = Theme.stroke) -> some View {
        background(fill, in: .rect(cornerRadius: radius))
            .overlay(RoundedRectangle(cornerRadius: radius).strokeBorder(border))
    }

    /// The one shadow: for what floats over the page, such as a toast or a drag preview.
    func floating() -> some View {
        shadow(color: .black.opacity(0.16), radius: 16, y: 6)
    }
}

extension EnvironmentValues {
    /// The appearance herder forces on its windows and sheets: dark, as the apps are dark only
    /// for now (`HerderScene`). A screenshot test sets nil to draw a sheet in light too.
    @Entry var forcedColorScheme: ColorScheme? = .dark
    /// Whether views take their touch layout (the iPhone's and iPad's) rather than the Mac's,
    /// such as `FlowProgress`'s bars. A test that draws an iPhone screen on the Mac sets it.
    @Entry var touchLayout: Bool = {
        #if os(iOS)
        true
        #else
        false
        #endif
    }()
    @Entry var layer = Layer.canvas
    /// The page margin in use: `Theme.margin`, or `Theme.paneMargin` in a list pane.
    @Entry var pageMargin = Theme.margin
}

extension View {
    /// Applies the `forcedColorScheme` in use: what every sheet and window root sets in place
    /// of `preferredColorScheme(.dark)`.
    func forcedColorScheme() -> some View {
        modifier(ForcedColorScheme())
    }
}

private struct ForcedColorScheme: ViewModifier {
    @Environment(\.forcedColorScheme) private var scheme

    func body(content: Content) -> some View {
        content.preferredColorScheme(scheme)
    }
}

extension View {
    /// Lays a page's scrolled content on the grid: the margin in use from its edges, at most
    /// `width` wide, from the leading edge under the page's title.
    func pageColumn(width: CGFloat = Theme.pageWidth) -> some View {
        modifier(PageColumn(width: width))
    }
}

private struct PageColumn: ViewModifier {
    let width: CGFloat
    @Environment(\.pageMargin) private var margin

    func body(content: Content) -> some View {
        content
            .frame(maxWidth: width, alignment: .leading)
            .padding(.horizontal, margin)
            .padding(.top, Space.p8)
            .padding(.bottom, Space.p24)
            .frame(maxWidth: .infinity, alignment: .leading)
    }
}

extension Color {
    /// A colour that follows the appearance: `light` in light mode, `dark` in dark mode.
    init(light: UInt32, dark: UInt32) {
        #if os(iOS)
        self.init(uiColor: UIColor { traits in
            UIColor(rgb: traits.userInterfaceStyle == .dark ? dark : light)
        })
        #else
        self.init(nsColor: NSColor(name: nil) { appearance in
            NSColor(rgb: appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua ? dark : light)
        })
        #endif
    }

    /// `light` in light mode, and white at `darkWhite` opacity over its layer in dark mode: the
    /// dark ramp's hover, selection and strokes.
    init(light: UInt32, darkWhite: Double) {
        #if os(iOS)
        self.init(uiColor: UIColor { traits in
            traits.userInterfaceStyle == .dark ? UIColor(white: 1, alpha: darkWhite) : UIColor(rgb: light)
        })
        #else
        self.init(nsColor: NSColor(name: nil) { appearance in
            appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
                ? NSColor(white: 1, alpha: darkWhite) : NSColor(rgb: light)
        })
        #endif
    }

    /// One colour in both appearances: for a colour that comes from data, such as the
    /// background a project chose. Screens never pass it a literal; a role does.
    init(rgb: UInt32) {
        self.init(light: rgb, dark: rgb)
    }
}

#if os(iOS)
private extension UIColor {
    convenience init(rgb: UInt32) {
        self.init(
            red: CGFloat((rgb >> 16) & 0xFF) / 255, green: CGFloat((rgb >> 8) & 0xFF) / 255,
            blue: CGFloat(rgb & 0xFF) / 255, alpha: 1)
    }
}
#else
private extension NSColor {
    convenience init(rgb: UInt32) {
        self.init(
            srgbRed: CGFloat((rgb >> 16) & 0xFF) / 255, green: CGFloat((rgb >> 8) & 0xFF) / 255,
            blue: CGFloat(rgb & 0xFF) / 255, alpha: 1)
    }
}
#endif

extension View {
    /// The default action's fill on a control that is not a `Button` with a herder style, such as the
    /// round send button: `Theme.accent` while `on`, else the plain `off` fill. Its label uses
    /// `Theme.onAccent` while on.
    func primaryFill<S: InsettableShape>(in shape: S, on: Bool = true, off: AnyShapeStyle = AnyShapeStyle(Theme.raised)) -> some View {
        background(on ? AnyShapeStyle(Theme.accent) : off, in: shape)
    }

    /// A choice that can be selected (a choice chip, a segment of options): the accent's subtle
    /// fill inside its border while `selected`, else the plain `off` fill.
    func selectionFill<S: InsettableShape>(in shape: S, selected: Bool, off: AnyShapeStyle = AnyShapeStyle(Theme.raised)) -> some View {
        background(selected ? AnyShapeStyle(Theme.accentSubtle) : off, in: shape)
            .overlay(shape.strokeBorder(selected ? Theme.accent : .clear))
    }
}

/// A box for an object you act on, such as a request; its content padded `padding` inside a
/// `surface()`. Lists of things are tables or rows, not cards.
struct Card<Content: View>: View {
    var padding: CGFloat = Space.p16
    @ViewBuilder var content: Content

    var body: some View {
        content
            .padding(padding)
            .frame(maxWidth: .infinity, alignment: .leading)
            .surface()
    }
}

extension String {
    /// The string as an identifier in running text or a row (an email, a host, a path, a
    /// branch): a line breaks only after its "@", "." or "/" (in an email only after its "@", so
    /// its domain stays whole), never at a hyphen inside it ("trash-can-01") and never right
    /// after a leading "~/" or "/". A word joiner goes on each
    /// side of every other character that is not a letter, a digit or a space, and a zero-width
    /// space after each break point; neither draws anything, and VoiceOver skips both. Only for
    /// display: never for text a user copies or types. Where the name may be longer than a
    /// line, use `NameText`, which falls back to `breakable`.
    var unbroken: String { joined(breakingAfter: ["@", "."], email: contains("@")) }

    /// The string as an identifier too long to keep whole: a line may break after any "-", "_",
    /// "@", "." or "/", never before one, so a part never starts with its separator.
    var breakable: String { joined(breakingAfter: ["-", "_", "@", "."], email: false) }

    /// Joins every character that is not a letter, a digit or a space to its neighbours, and
    /// lets a line break after `breakingAfter` and after "/" (not after a leading "/" or "~/");
    /// in an `email` not after ".".
    private func joined(breakingAfter: Set<Character>, email: Bool) -> String {
        var out = ""
        var previous: Character?
        for character in self {
            if character.isLetter || character.isNumber || character.isWhitespace {
                out.append(character)
            } else if (breakingAfter.contains(character) || character == "/")
                        && !(character == "/" && (previous == nil || previous == "~"))
                        && !(character == "." && email) {
                out += "\u{2060}\(character)\u{200B}"
            } else {
                out += "\u{2060}\(character)\u{2060}"
            }
            previous = character
        }
        return out
    }
}
