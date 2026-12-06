import SwiftUI

/// herder's button: a `Button` with one of these styles, sized by `controlSize`.
///
/// - `.primary`: the one action a page, sheet or card is for. At most one per view.
/// - `.secondary`: every other action that deserves a button.
/// - `.ghost`: actions in toolbars and dense rows that should not draw the eye.
/// - `.danger`: opens a removal (`Remove…`, `Forget…`), which then asks in a
///   `DestructiveConfirmation`. Never the default action.
/// - `.dangerSolid`: the button that carries the removal out, inside the confirmation only.
///
/// Sizes: `.controlSize(.small)` (sm) in rows, cards and section headers; the default
/// `.regular` (md) in page headers, forms and sheets; `.large` (lg) for full-width buttons. For
/// a full-width button give its label `.frame(maxWidth: .infinity)`.
///
/// ```swift
/// Button("Add Account", systemImage: "plus") { … }.buttonStyle(.primary)
/// Button("Edit…") { … }.buttonStyle(.secondary).controlSize(.small)
/// ```
struct HerderButtonStyle: ButtonStyle {
    enum Kind { case primary, secondary, ghost, danger, dangerSolid }
    var kind: Kind

    init(_ kind: Kind) { self.kind = kind }

    func makeBody(configuration: Configuration) -> some View {
        HerderButtonBody(configuration: configuration, kind: kind)
    }
}

extension ButtonStyle where Self == HerderButtonStyle {
    static var primary: HerderButtonStyle { HerderButtonStyle(.primary) }
    static var secondary: HerderButtonStyle { HerderButtonStyle(.secondary) }
    static var ghost: HerderButtonStyle { HerderButtonStyle(.ghost) }
    static var danger: HerderButtonStyle { HerderButtonStyle(.danger) }
    static var dangerSolid: HerderButtonStyle { HerderButtonStyle(.dangerSolid) }
}

private struct HerderButtonBody: View {
    let configuration: ButtonStyleConfiguration
    let kind: HerderButtonStyle.Kind
    @Environment(\.controlSize) private var size
    @Environment(\.isEnabled) private var enabled
    @State private var hovered = false

    /// The removal's button, until its name is typed, keeps a readable label: outlined in red
    /// rather than faded, and solid only once it can act.
    private var waiting: Bool { kind == .dangerSolid && !enabled }

    var body: some View {
        let small = size == .small || size == .mini
        let shape = RoundedRectangle(cornerRadius: small ? Radius.sm : Radius.md)
        configuration.label
            .labelStyle(ButtonLabelStyle())
            .font(small ? ButtonFont.small : ButtonFont.regular)
            .lineLimit(1)
            .foregroundStyle(foreground)
            .padding(.horizontal, small ? Space.p8 : size == .large ? Space.p16 : Space.p12)
            .frame(minHeight: ControlHeight.of(size), maxHeight: ControlHeight.of(size))
            .background(fill, in: shape)
            .overlay(shape.strokeBorder(border))
            .opacity(enabled || waiting ? (configuration.isPressed ? 0.8 : 1) : 0.45)
            .contentShape(shape)
            .onHover { hovered = $0 && enabled }
            .animation(Motion.quick, value: hovered)
            .animation(Motion.quick, value: enabled)
            .hitTarget()
    }

    private var foreground: Color {
        if waiting { return Theme.danger }
        switch kind {
        case .primary, .dangerSolid: return Theme.onAccent
        case .secondary: return Theme.text
        case .ghost: return hovered ? Theme.text : Theme.secondary
        case .danger: return Theme.danger
        }
    }

    private var fill: AnyShapeStyle {
        if waiting { return AnyShapeStyle(.card) }
        return switch kind {
        case .primary: AnyShapeStyle(Theme.accent.opacity(hovered ? 0.88 : 1))
        case .dangerSolid: AnyShapeStyle(Theme.dangerStrong.opacity(hovered ? 0.88 : 1))
        case .secondary: hovered ? AnyShapeStyle(Theme.raised) : AnyShapeStyle(.card)
        case .ghost: AnyShapeStyle(hovered ? Theme.raised : .clear)
        case .danger: hovered ? AnyShapeStyle(Theme.dangerSubtle) : AnyShapeStyle(.card)
        }
    }

    private var border: Color {
        if waiting { return Theme.dangerBorder }
        return switch kind {
        case .primary, .dangerSolid, .ghost: .clear
        case .secondary: Theme.strokeStrong
        case .danger: Theme.dangerBorder
        }
    }
}

private enum ButtonFont {
    #if os(macOS)
    static let regular = Font.system(size: 13, weight: .medium)
    static let small = Font.system(size: 12, weight: .medium)
    #else
    static let regular = Font.subheadline.weight(.semibold)
    static let small = Font.footnote.weight(.semibold)
    #endif
}

/// A button's icon and title: the icon a step smaller, 6 pt before the title.
private struct ButtonLabelStyle: LabelStyle {
    func makeBody(configuration: Configuration) -> some View {
        HStack(spacing: Space.p6) {
            configuration.icon.imageScale(.small)
            configuration.title
        }
    }
}

/// A square button that is only an icon: toolbars, a sheet's close, a row's trailing action.
/// `help` is its tooltip and its VoiceOver label, so it is never optional. Ghost by default;
/// `bordered` for one that stands alone on a card.
struct IconButton: View {
    let symbol: String
    let help: String
    /// The shortcut its tooltip names, with its key as bound now.
    var shortcut: Shortcut?
    var bordered = false
    var role: ButtonRole?
    let action: () -> Void

    var body: some View {
        Button(role: role, action: action) {
            Image(systemName: symbol)
        }
        .buttonStyle(IconButtonStyle(bordered: bordered, danger: role == .destructive))
        .tooltip(shortcut.map { Keymap.shared.help(help, $0) } ?? help)
        .accessibilityLabel(help)
    }
}

/// The look of `IconButton`, for a `Menu` or `ShareLink` whose label is an icon alone
/// (`MoreMenu`).
struct IconButtonStyle: ButtonStyle {
    var bordered = false
    var danger = false

    func makeBody(configuration: Configuration) -> some View {
        IconButtonBody(configuration: configuration, bordered: bordered, danger: danger)
    }
}

private struct IconButtonBody: View {
    let configuration: ButtonStyleConfiguration
    let bordered: Bool
    let danger: Bool
    @Environment(\.controlSize) private var size
    @Environment(\.isEnabled) private var enabled
    @State private var hovered = false

    var body: some View {
        let side = ControlHeight.of(size)
        let shape = RoundedRectangle(cornerRadius: size == .small ? Radius.sm : Radius.md)
        configuration.label
            .font((size == .small ? Font.footnote : Font.callout).weight(.medium))
            .foregroundStyle(danger ? Theme.danger : hovered ? Theme.text : Theme.secondary)
            .frame(width: side, height: side)
            .background(hovered ? AnyShapeStyle(danger ? Theme.dangerSubtle : Theme.raised)
                        : bordered ? AnyShapeStyle(.card) : AnyShapeStyle(.clear), in: shape)
            .overlay(shape.strokeBorder(bordered ? Theme.strokeStrong : .clear))
            .opacity(enabled ? (configuration.isPressed ? 0.7 : 1) : 0.45)
            .contentShape(shape)
            .onHover { hovered = $0 && enabled }
            .animation(Motion.quick, value: hovered)
            .hitTarget()
    }
}

// MARK: - Thin wrappers over `HerderButtonStyle`. New code uses `Button` with a style instead.

/// A page header's labelled action, md; in a narrow header (`compactActions`) a `HeaderLabel` of
/// its icon alone, its title in the tooltip. `prominent` for the page's one primary action.
struct PaneButton: View {
    let title: String
    let symbol: String
    var prominent = false
    let action: () -> Void
    @Environment(\.compactActions) private var compact

    var body: some View {
        if compact {
            Button(action: action) { HeaderLabel(symbol: symbol) }
                .buttonStyle(.plain)
                .help(title)
                .accessibilityLabel(title)
        } else {
            Button(action: action) { Label(title, systemImage: symbol) }
                .buttonStyle(HerderButtonStyle(prominent ? .primary : .secondary))
                .fixedSize()
                .help(title)
        }
    }
}

/// A small action inside a card, a row or a section header: sm, secondary, or primary when
/// `prominent`.
struct PillButton: View {
    let title: String
    var symbol: String?
    var prominent = false
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            if let symbol { Label(title, systemImage: symbol) } else { Text(title) }
        }
        .buttonStyle(HerderButtonStyle(prominent ? .primary : .secondary))
        .controlSize(.small)
        .fixedSize()
    }
}

/// A settings sheet's button, md: `primary`, `plain` (secondary), `quiet` (ghost) or
/// `destructive` (danger).
struct SettingsButton: View {
    enum Style { case primary, plain, quiet, destructive }
    let title: String
    var style = Style.plain
    let action: () -> Void

    var body: some View {
        Button(role: style == .destructive ? .destructive : nil, action: action) {
            Text(title).frame(minWidth: style == .primary ? 56 : 0)
        }
        .buttonStyle(HerderButtonStyle(kind))
    }

    private var kind: HerderButtonStyle.Kind {
        switch style {
        case .primary: .primary
        case .plain: .secondary
        case .quiet: .ghost
        case .destructive: .danger
        }
    }
}

/// The button of a `DangerZone` row: it opens a `DestructiveConfirmation`, so its title ends
/// in "…".
struct DangerButton: View {
    let title: String
    let action: () -> Void

    var body: some View {
        Button(title, role: .destructive, action: action)
            .buttonStyle(.danger)
            .fixedSize()
    }
}

/// A full-width, lg button of an approval-style sheet: primary, danger ("Not mine"), or
/// secondary.
struct WideButton: View {
    let title: String
    var primary = false
    var danger = false
    let action: () -> Void

    var body: some View {
        Button(role: danger ? .destructive : nil, action: action) {
            Text(title).frame(maxWidth: .infinity)
        }
        .buttonStyle(HerderButtonStyle(primary ? .primary : danger ? .danger : .secondary))
        .controlSize(.large)
    }
}

/// A full-width, lg button that runs an async action, a spinner in its title's place while it
/// runs, and disabled meanwhile.
struct ActionButton: View {
    enum Style { case primary, secondary }
    let title: String
    let style: Style
    let action: () async -> Void
    @State private var running = false

    var body: some View {
        Button {
            running = true
            Task {
                await action()
                running = false
            }
        } label: {
            Group {
                if running { ProgressView().controlSize(.small).tint(style == .primary ? Theme.onAccent : Theme.text) } else { Text(title) }
            }
            .frame(maxWidth: .infinity)
        }
        .buttonStyle(HerderButtonStyle(style == .primary ? .primary : .secondary))
        .controlSize(.large)
        .disabled(running)
    }
}
