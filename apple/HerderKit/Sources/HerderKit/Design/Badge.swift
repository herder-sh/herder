import SwiftUI

/// A small label that states a fact about the thing beside it: "Fallback", "Owner",
/// "Signed out". Secondary text with an optional glyph, as System Settings writes a row's facts:
/// no pill, no outline, no fill; `tone` colours only the glyph. With `dot` it is a state: a
/// coloured dot and a word ("● Connected"). It is not clickable.
///
/// Do: one or two words, sentence case. Don't: a sentence, an action, or a badge for a default.
struct Badge: View {
    let text: String
    var symbol: String?
    var tone = Tone.neutral
    /// Draws the tone as a dot before neutral text, for a state.
    var dot = false

    init(text: String, symbol: String? = nil, tone: Tone = .neutral, dot: Bool = false) {
        self.text = text
        self.symbol = symbol
        self.tone = tone
        self.dot = dot
    }

    init(_ text: String, symbol: String? = nil, tone: Tone = .neutral, dot: Bool = false) {
        self.init(text: text, symbol: symbol, tone: tone, dot: dot)
    }

    var body: some View {
        HStack(spacing: Space.p4) {
            if dot { Circle().fill(tone.foreground).frame(width: 6, height: 6) }
            if let symbol { Image(systemName: symbol).imageScale(.small).foregroundStyle(tone == .neutral ? Theme.secondary : tone.foreground) }
            Text(text).lineLimit(1).foregroundStyle(Theme.secondary)
        }
        .font(Theme.caption)
        .frame(minHeight: 18)
        // Its whole words before its neighbours', but no wider than its place: fixed, a long
        // state ("127.0.0.1:…: connecting: Connection refused…") ran off the iPhone's screen.
        .fixedSize(horizontal: false, vertical: true)
        .layoutPriority(1)
    }
}

/// How many things need you: the attention dot, then the number in secondary text ("● 2"),
/// as every app writes it ("Needs you ● 2"): Tasks' Needs you column, its row on iPhone and the
/// sidebar's Tasks. No capsule, no fill, no red.
///
/// Do: only for what waits on the person. Don't: counts of anything else (those are tertiary
/// text beside a title, as `SectionHeader` draws them), or a badge of 0.
struct CountBadge: View {
    let count: Int

    var body: some View {
        HStack(spacing: Space.p4) {
            Circle().fill(Theme.attention).frame(width: 6, height: 6)
            Text("\(count)")
                .font(Theme.caption.weight(.medium).monospacedDigit())
                .foregroundStyle(Theme.secondary)
        }
        .frame(minHeight: 18)
        .fixedSize()
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(count) need\(count == 1 ? "s" : "") you")
    }
}

/// Where something lives, and so what a change to it reaches: a hub (every machine on it), all
/// of the user's machines, one machine, or this device. Two things that look the same but live
/// in different places, such as a hub login and a machine login with one email, each carry a
/// `ScopeTag`; a removal states its scope in its `DestructiveConfirmation`.
enum Scope: Hashable {
    /// On a hub, so on every machine connected to it; the hub's name, empty when not known.
    case hub(String)
    /// On each of the user's machines.
    case allMachines
    /// On one machine; its name.
    case machine(String)
    /// On the device in hand only.
    case device
    /// Held by one chat bot, such as a person it answers or a fact it remembers: the bot's name
    /// and its machine's.
    case bot(String, machine: String)

    /// Whether a change here reaches more than one machine.
    var isFleetWide: Bool {
        switch self {
        case .hub, .allMachines: true
        case .machine, .device, .bot: false
        }
    }

    /// The tag's text: "Hub · all machines", "trash-can-01".
    var tag: String {
        switch self {
        case .hub: "Hub · all machines"
        case .allMachines: "All your machines"
        case .machine(let name): name
        case .device: "This device"
        case .bot(let name, let machine): "\(name) on \(machine)"
        }
    }

    /// The place, after "from" or "on": "hub studio", "trash-can-01".
    var place: String {
        switch self {
        case .hub(let name): name.isEmpty ? "the hub" : "hub \(name)"
        case .allMachines: "all your machines"
        case .machine(let name): name
        case .device: "this device"
        case .bot(let name, _): "bot \(name)"
        }
    }

    /// What a change here reaches, as a sentence's end: "every machine on hub studio",
    /// "only trash-can-01".
    var reach: String {
        switch self {
        case .hub: "every machine on \(place)"
        case .allMachines: "every machine you own"
        case .machine(let name): "only \(name)"
        case .device: "only this device"
        case .bot(let name, let machine): "only bot \(name) on \(machine)"
        }
    }

    var symbol: String {
        switch self {
        case .hub: return "point.3.filled.connected.trianglepath.dotted"
        case .allMachines: return "square.stack.3d.up"
        case .machine: return "desktopcomputer"
        case .bot: return "bubble.left.and.bubble.right"
        case .device:
            #if os(iOS)
            return "iphone"
            #else
            return "laptopcomputer"
            #endif
        }
    }
}

/// A `Scope` as a tag: each scope with its own glyph and words ("Hub · all machines",
/// "trash-can-01"), so a hub login and a machine login never look alike; the glyph is grey for
/// every scope, as colour is kept for state. Its tooltip spells out the reach.
struct ScopeTag: View {
    let scope: Scope

    init(_ scope: Scope) { self.scope = scope }

    var body: some View {
        Badge(text: scope.tag, symbol: scope.symbol)
            .help("On \(scope.place): reaches \(scope.reach)")
            .accessibilityLabel("Scope: \(scope.tag)")
    }
}

extension Urgency {
    /// The tone a state's badge or callout takes.
    var tone: Tone {
        switch self {
        case .needsYou: .warning
        case .failing: .danger
        case .running: .neutral
        case .done: .neutral
        case .quiet: .neutral
        }
    }
}

// MARK: - Thin wrappers over `Badge`. New code uses `Badge` instead.

/// A state after a page's title: "● Connected · 38 ms". A `Badge` with a dot.
struct StatusChip: View {
    let text: String
    var urgency = Urgency.quiet

    var body: some View {
        Badge(text: text, tone: urgency.tone, dot: true)
    }
}

/// A label with an optional icon: model, account, machine, mode. A neutral `Badge`, or one in
/// `tint`.
struct Chip: View {
    var symbol: String?
    let text: String
    var tint: Color?

    var body: some View {
        Badge(text: text, symbol: symbol, tone: tint.map(Tone.custom) ?? .neutral)
    }
}

/// A quiet label: "this device", "✓ ready". A neutral `Badge`, or one in `tint`.
struct Pill: View {
    let text: String
    var tint: Color?

    var body: some View {
        Badge(text: text, tone: tint.map(Tone.custom) ?? .neutral)
    }
}
