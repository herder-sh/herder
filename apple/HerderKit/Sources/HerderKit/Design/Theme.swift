import SwiftUI

#if os(iOS)
import UIKit
#else
import AppKit
#endif

/// herder's design tokens: colour roles, type, layout. Every view takes its colours, fonts,
/// spacing, radii and motion from here (`Theme`, `Space`, `Radius`, `Motion`, `ControlHeight`);
/// none uses a literal. `apple/HerderKit/DESIGN.md` says when to use each, and
/// `DesignGallery` draws them all.
///
/// The palette is neutral grey with one interactive blue, as Vercel's Geist is: surfaces a step
/// apart, 1 pt borders instead of shadows, three text levels, and colour spent only on meaning
/// (needs you, success, danger). Each role has a light and a dark value.
enum Theme {
    // MARK: Surfaces, lowest first. Views paint the layer they are on with `.ground` and a card
    // on it with `.card` (`Layer`), rather than these.

    /// The canvas: under a page, a session and the empty detail pane.
    static let canvas = Color(light: 0xFAFAFA, dark: 0x111111)
    /// The sidebar and a list pane, one step from the canvas beside them.
    static let pane = Color(light: 0xF4F4F4, dark: 0x161616)
    /// A card, a settings group, a table's box, the composer: on the canvas or a pane.
    static let card = Color(light: 0xFFFFFF, dark: 0x1A1A1A)
    /// A sheet and a popover.
    static let sheet = Color(light: 0xF7F7F7, dark: 0x1C1C1C)
    /// A card, a settings group or a field inside a sheet.
    static let cardInSheet = Color(light: 0xFFFFFF, dark: 0x242424)
    /// A neutral fill above any card: a row's hover and selection, a badge, a secondary button,
    /// a code block.
    static let raised = Color(light: 0xEFEFEF, dark: 0x272727)

    // MARK: Borders. One point wide, always.

    /// A card's, a field's, a table row's edge; where two equal layers meet.
    static let stroke = Color(light: 0xE5E5E5, dark: 0x2B2B2B)
    /// A border that must read on its own: a secondary button, a focused field's outer ring.
    static let strokeStrong = Color(light: 0xD0D0D0, dark: 0x3D3D3D)

    // MARK: Text, three levels.

    /// Titles, values, what the user reads first.
    static let text = Color(light: 0x171717, dark: 0xEDEDED)
    /// Descriptions, labels of values, a page's status sentence.
    static let secondary = Color(light: 0x525252, dark: 0xA1A1A1)
    /// Meta: times, counts, hints, placeholders, column headers.
    static let tertiary = Color(light: 0x737373, dark: 0x7E7E7E)

    // MARK: Accent: the one interactive colour.

    /// The primary button's fill, links, "+ Add …" rows, focus, a selected choice. Nothing that
    /// is not clickable or selected is blue.
    static let accent = Color(light: 0x0068D6, dark: 0x0A84FF)
    /// Text and icons on `accent`.
    static let onAccent = Color.white
    /// The fill of a selected choice and an info callout.
    static let accentSubtle = Color(light: 0xEBF3FE, dark: 0x0F2236)
    /// The border of a selected choice and an info callout.
    static let accentBorder = Color(light: 0xB9D4F6, dark: 0x1E426B)

    // MARK: Status. Never colour alone: a glyph or a word carries each too (`StatusGlyph`).

    /// Needs you: approvals, questions, anything waiting on the user. Also a warning callout's
    /// colour, as a warning is something to look at.
    static let attention = Color(light: 0xA35200, dark: 0xF5A524)
    static let attentionSubtle = Color(light: 0xFFF6E5, dark: 0x271D0B)
    static let attentionBorder = Color(light: 0xF3D9A6, dark: 0x5A4112)
    /// Done, passing, connected, a switch that is on.
    static let success = Color(light: 0x1A7F37, dark: 0x3FB950)
    static let successSubtle = Color(light: 0xEAF6EE, dark: 0x0E2216)
    static let successBorder = Color(light: 0xBCE3C8, dark: 0x1E4A2C)
    /// An error, a failed turn, a closed PR, an offline machine: a state, not an action.
    static let failure = Color(light: 0xCB2A2F, dark: 0xFF6166)
    /// Running.
    static let running = accent
    /// Waiting for capacity, and idle.
    static let waiting = Color(light: 0x8F8F8F, dark: 0x8F8F8F)
    static let idle = Color(light: 0xBDBDBD, dark: 0x5C5C5C)
    static let merged = Color(light: 0x8445BC, dark: 0xBF7AF0)
    /// A plan limit running low: not amber, as it needs no answer yet.
    static let limit = Color(light: 0xB4467F, dark: 0xE57BB8)
    /// Links in prose.
    static let link = Color(light: 0x0068D6, dark: 0x52A8FF)
    /// Marks a child session: its banner, header edge and composer.
    static let child = Color(light: 0x6E56CF, dark: 0x9D8CF0)

    // MARK: Danger: what removes, forgets or cannot be undone, and nothing else.

    /// A danger button's label, a destructive menu item, a danger callout's icon.
    static let danger = Color(light: 0xCB2A2F, dark: 0xFF6166)
    /// The fill of a danger callout and of a danger button under the pointer.
    static let dangerSubtle = Color(light: 0xFFF0F0, dark: 0x2A1314)
    /// The border of a danger callout, a danger button and the danger zone.
    static let dangerBorder = Color(light: 0xF6C6C8, dark: 0x5A1F23)
    /// The fill of the one button that carries out a removal, in `DestructiveConfirmation`.
    static let dangerStrong = Color(light: 0xD93036, dark: 0xE5484D)

    // MARK: Chat.

    /// The user's own messages.
    static let bubble = Color(light: 0xEBEBEB, dark: 0x262626)
    static let onBubble = Color(light: 0x171717, dark: 0xEDEDED)
    /// The ground of inline code in a bubble.
    static let onBubbleCode = onBubble.opacity(0.1)

    /// A switch that is off: a clearly visible track under its white knob. On, it is `success`.
    static let switchOff = Color(light: 0xD4D4D4, dark: 0x3A3A3A)
    /// The fills of a person's initials (`Avatar`), white on each in both appearances.
    static let avatars: [Color] = [0x6A5ACD, 0x2F8F83, 0xB5653A, 0x3D7FC1, 0xA8508F, 0x7A8A35]
        .map { Color(light: $0, dark: $0) }

    // MARK: Type. The Mac uses the scale's point sizes; iOS the Dynamic Type styles nearest them.

    #if os(macOS)
    /// A page's title.
    static let page = Font.system(size: 20, weight: .semibold)
    /// A sheet's title, an empty state's, a confirmation's.
    static let heading = Font.system(size: 15, weight: .semibold)
    /// A section header, a row's title.
    static let title = Font.system(size: 13, weight: .semibold)
    /// A button, a form field's label, a key in a key/value list.
    static let label = Font.system(size: 13, weight: .medium)
    /// Body text and values.
    static let body = Font.system(size: 13)
    /// Times, counts, hints, a row's second line.
    static let meta = Font.system(size: 11.5)
    /// A badge, a table's column titles.
    static let caption = Font.system(size: 11, weight: .medium)
    #else
    static let page = Font.title2.weight(.semibold)
    static let heading = Font.headline
    static let title = Font.subheadline.weight(.semibold)
    static let label = Font.subheadline.weight(.medium)
    static let body = Font.subheadline
    static let meta = Font.footnote
    static let caption = Font.caption.weight(.medium)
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
    /// A settings page's column (`DetailPage`), centred in the room beside its index.
    static let settingsWidth: CGFloat = 880
    /// A page header's height, the sidebar's top bar's on the Mac, so their lines meet.
    static let headerHeight: CGFloat = 52
    /// A section heading's line (Today, Accounts), over its rows.
    static let sectionHeight: CGFloat = 32
    /// A row of one line, and a row with a second line under its title. iOS rows grow from them
    /// with Dynamic Type.
    static let rowHeight: CGFloat = 44
    static let tallRowHeight: CGFloat = 52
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

/// Motion: short and functional. Under Reduce Motion, `Motion.animation(_:)` gives none.
enum Motion {
    /// Hover and press: a fill fading in.
    static let quick = Animation.easeOut(duration: 0.12)
    /// A disclosure opening, a row appearing, a sort.
    static let standard = Animation.easeInOut(duration: 0.2)
    /// Something arriving that should be noticed: a callout, a sheet's step.
    static let emphasis = Animation.spring(duration: 0.35, bounce: 0.12)
}

/// The heights of buttons and fields, by `controlSize`: `.small` (sm) inside rows, cards and
/// section headers, `.regular` (md) in page headers, forms and sheets, `.large` (lg) for the
/// full-width buttons of a sheet's footer on iOS and of request cards.
enum ControlHeight {
    #if os(macOS)
    static let sm: CGFloat = 24
    static let md: CGFloat = 32
    static let lg: CGFloat = 40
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

/// The meaning a badge, a callout or a status carries, and its colours.
enum Tone: Hashable {
    case neutral, info, success, warning, danger
    /// A colour of its own, for a status the tones do not cover (merged, a child session).
    case custom(Color)

    /// Its text and icon colour.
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

    /// Its quiet fill.
    var fill: Color {
        switch self {
        case .neutral: Theme.raised
        case .info: Theme.accentSubtle
        case .success: Theme.successSubtle
        case .warning: Theme.attentionSubtle
        case .danger: Theme.dangerSubtle
        case .custom(let color): color.opacity(0.14)
        }
    }

    /// Its border.
    var border: Color {
        switch self {
        case .neutral: Theme.stroke
        case .info: Theme.accentBorder
        case .success: Theme.successBorder
        case .warning: Theme.attentionBorder
        case .danger: Theme.dangerBorder
        case .custom(let color): color.opacity(0.35)
        }
    }

    /// The SF Symbol a callout of this tone leads with.
    var symbol: String {
        switch self {
        case .neutral, .info, .custom: "info.circle.fill"
        case .success: "checkmark.circle.fill"
        case .warning: "exclamationmark.triangle.fill"
        case .danger: "exclamationmark.octagon.fill"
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
    /// to `radius`. Elevation in herder is this border, not a shadow; only what floats over
    /// the page (a popover, a toast) adds `floating()`.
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
    /// The primary fill on a control that is not a `Button` with a herder style, such as the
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
