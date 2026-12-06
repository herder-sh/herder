import SwiftUI

/// Where something lives, and so what removing it reaches: a hub (every machine on it), all of
/// the user's machines, one machine, or this device.
enum Scope: Hashable {
    /// On a hub, so on every machine connected to it; the hub's name, empty when not known.
    case hub(String)
    /// On each of the user's machines.
    case allMachines
    /// On one machine; its name.
    case machine(String)
    /// On the device in hand only.
    case device

    /// Whether a change here reaches more than one machine.
    var isFleetWide: Bool {
        switch self {
        case .hub, .allMachines: true
        case .machine, .device: false
        }
    }

    /// The place, after "from" or "on": "hub studio", "trash-can-01".
    var place: String {
        switch self {
        case .hub(let name): name.isEmpty ? "the hub" : "hub \(name)"
        case .allMachines: "all your machines"
        case .machine(let name): name
        case .device: "this device"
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
        }
    }
}

/// A removal stated in full, for `DestructiveConfirmation`: what goes (`object` and its
/// `identity`), where from (`scope`), what else is lost, and whether it can be undone. Every
/// removal, forget, delete or sign-out asks through one of these.
struct DestructiveAction: Identifiable {
    let id = UUID()
    /// "Remove", "Delete", "Forget", "Sign out".
    let verb: String
    /// What kind of thing it is, lowercase: "hub login", "Claude login", "machine".
    let object: String
    /// The thing itself, as the user knows it: "ops@acme.com", "trash-can-01". The name typed
    /// to confirm.
    let identity: String
    /// A second name that tells it apart from a namesake, such as its label.
    var detail = ""
    /// Where it is removed from.
    let scope: Scope
    /// The word before the scope's place: "from" (Remove … from trash-can-01?) or "on"
    /// (Forget … on this device?).
    var preposition = "from"
    /// What else goes with it, a plain sentence each.
    var consequences: [String] = []
    /// How to get it back, if it can be. Nil when it cannot be undone.
    var recovery: String?
    /// What is lost for good, said in place of "This can’t be undone." when there is more to
    /// say: "The sign-in is deleted. To use … again, someone has to sign in again."
    var irreversible: String?
    /// Carries the removal out: nil once done, else the refusal to show.
    let perform: @MainActor () async -> String?

    /// Whether the user must type `identity` to confirm: when it cannot be undone, or when it
    /// reaches more than one machine.
    var needsTyping: Bool { recovery == nil || scope.isFleetWide }

    /// The question: "Delete hub login ops@acme.com from hub studio?"
    var title: String { "\(verb) \(object) \(identity) \(preposition) \(scope.place)?" }

    /// The button names the scope again: "Delete from hub studio", "Forget on this device".
    var confirmTitle: String { "\(verb) \(preposition) \(scope.place)" }

    /// Whether `typed` confirms it: `identity`, ignoring case and surrounding spaces.
    func confirms(_ typed: String) -> Bool {
        !needsTyping || typed.trimmingCharacters(in: .whitespacesAndNewlines)
            .caseInsensitiveCompare(identity) == .orderedSame
    }
}

extension View {
    /// Asks before `action` is carried out, in a `DestructiveConfirmation` sheet; setting it
    /// shows the sheet, which clears it when done or cancelled.
    func destructiveConfirmation(_ action: Binding<DestructiveAction?>) -> some View {
        sheet(item: action) { DestructiveConfirmation(action: $0) }
    }
}

/// The one way herder asks before removing something: the object and its identity, what the
/// removal reaches, what else is lost, whether it can be undone, and, where it cannot be or
/// reaches more than one machine, the name typed first. Escape cancels; the removal is a red
/// button that names the scope again.
struct DestructiveConfirmation: View {
    let action: DestructiveAction
    @State private var typed: String
    @State private var running = false
    @State private var refusal: String?
    @Environment(\.dismiss) private var dismiss

    init(action: DestructiveAction, typed: String = "") {
        self.action = action
        _typed = State(initialValue: typed)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(action.title)
                .font(.title3.weight(.bold)).foregroundStyle(Theme.text)
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityAddTraits(.isHeader)
            VStack(alignment: .leading, spacing: 8) {
                if !action.detail.isEmpty {
                    Text(action.detail).foregroundStyle(Theme.tertiary)
                }
                Text("Reaches \(action.scope.reach).")
                    .fontWeight(action.scope.isFleetWide ? .semibold : .regular)
                    .foregroundStyle(action.scope.isFleetWide ? Theme.danger : Theme.text)
                    .accessibilityIdentifier("destructive-reach")
                ForEach(action.consequences, id: \.self) { Text($0).foregroundStyle(Theme.secondary) }
                Text(action.recovery ?? action.irreversible ?? "This can’t be undone.")
                    .foregroundStyle(action.recovery == nil ? Theme.text : Theme.secondary)
            }
            .font(.subheadline)
            .fixedSize(horizontal: false, vertical: true)
            if action.needsTyping {
                VStack(alignment: .leading, spacing: 6) {
                    Text("To confirm, type \(Text(action.identity).bold())")
                        .font(.footnote).foregroundStyle(Theme.secondary)
                    InputBox(placeholder: action.identity, text: $typed, mono: true)
                        .accessibilityIdentifier("destructive-type")
                        .onSubmit { if action.confirms(typed) { perform() } }
                }
            }
            if let refusal {
                Text(refusal).font(.footnote).foregroundStyle(Theme.failure)
                    .fixedSize(horizontal: false, vertical: true)
            }
            HStack(spacing: 10) {
                Spacer()
                Button("Cancel") { dismiss() }
                    .buttonStyle(.plain)
                    .font(.subheadline.weight(.semibold)).foregroundStyle(Theme.text)
                    .padding(.horizontal, 14).frame(height: 34)
                    .background(Theme.raised, in: .rect(cornerRadius: 8))
                    .keyboardShortcut(.cancelAction)
                    .accessibilityIdentifier("destructive-cancel")
                Button(role: .destructive) { perform() } label: {
                    if running { ProgressView().controlSize(.small).tint(.white) } else { Text(action.confirmTitle) }
                }
                .buttonStyle(.plain)
                .font(.subheadline.weight(.semibold)).foregroundStyle(.white)
                .padding(.horizontal, 14).frame(height: 34)
                .background(Theme.danger.opacity(action.confirms(typed) ? 1 : 0.35), in: .rect(cornerRadius: 8))
                .disabled(running || !action.confirms(typed))
                .accessibilityIdentifier("destructive-confirm")
            }
            .padding(.top, 4)
        }
        .padding(20)
        #if os(macOS)
        .frame(width: 440, alignment: .leading)
        #endif
        .layer(.sheet)
        .interactiveDismissDisabled(running)
        #if os(iOS)
        .presentationDetents([.medium, .large])
        .presentationBackground(Theme.sheet)
        #endif
        .preferredColorScheme(.dark)
    }

    private func perform() {
        guard !running else { return }
        running = true
        refusal = nil
        Task {
            let refused = await action.perform()
            running = false
            if let refused { refusal = refused } else { dismiss() }
        }
    }
}
