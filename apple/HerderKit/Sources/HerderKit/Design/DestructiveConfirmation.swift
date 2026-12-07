import SwiftUI

/// A removal stated in full, for `DestructiveConfirmation`: what goes (`object` and its
/// `identity`), where from (`scope`), what that reaches, what else is lost, and whether it can
/// be undone. Every removal, forget, delete or sign-out in herder is one of these; none asks in
/// a bare alert.
struct DestructiveAction: Identifiable {
    let id = UUID()
    /// "Remove", "Delete", "Forget", "Sign out".
    let verb: String
    /// What kind of thing it is, lowercase: "Claude login", "machine", "passkey".
    let object: String
    /// The thing itself, as the user knows it: "ops@acme.com", "trash-can-01". The name typed
    /// to confirm.
    let identity: String
    /// A second name that tells it apart from a namesake, shown as a quiet line under it: a
    /// label, when two logins share an email. Never a file name or an internal id; empty unless
    /// it is needed.
    var detail = ""
    /// Where it is removed from.
    let scope: Scope
    /// The word before the scope's place in the title: "from" (Remove … from hub studio?) or
    /// "on" (Forget … on this device?).
    var preposition = "from"
    /// What happens with it, a sentence each, under the question: "2 sessions on
    /// trash-can-01 stop."
    var consequences: [String] = []
    /// How to get it back, if it can be: "Add it again; its login stays in its config
    /// directory." Nil when it cannot be undone.
    var recovery: String?
    /// What is lost for good, in the red "This can’t be undone" line when `recovery` is nil,
    /// without naming the thing again: "The sign-in is deleted. Someone has to sign in to
    /// Claude again to use it." Nil says herder can't bring it back.
    var irreversible: String?
    /// Carries the removal out: nil once done, else the refusal to show.
    let perform: @MainActor () async -> String?

    /// Whether the user must type `identity` to confirm: when it cannot be undone, or when it
    /// reaches more than one machine.
    var needsTyping: Bool { recovery == nil || scope.isFleetWide }

    /// The red callout's message when it cannot be undone.
    var irreversibleMessage: String {
        irreversible ?? "herder can’t bring it back once it’s gone."
    }

    /// The question, naming only what is removed: "Remove this Claude login?". The thing itself
    /// and where it goes from are each said once, in the facts under it.
    var title: String { "\(verb) this \(object)?" }

    /// The button that carries it out names the scope again: "Remove from hub studio",
    /// "Forget on this device".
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

/// The one way herder asks before removing something. It states, so a wrong click cannot be
/// misread:
///
/// 1. what is removed, in the question ("Remove this Claude login?"), with what happens under it;
/// 2. the thing by its name, once, as a fact;
/// 3. where from, once, as what removing it there reaches ("Every machine on hub studio" vs
///    "Only trash-can-01"), with its scope's glyph;
/// 4. whether it can be undone, and how: a red glyph and what is lost for good, or how to get
///    it back, without naming the thing again.
///
/// A removal that cannot be undone or that reaches more than one machine asks the user to type
/// its name. Escape cancels and Return never removes (but in the typed name's field, once it
/// matches); the removal is a red button that names the scope again.
struct DestructiveConfirmation: View {
    let action: DestructiveAction
    @State private var typed: String
    @State private var running = false
    @State private var refusal: String?
    @Environment(\.dismiss) private var dismiss
    @Environment(\.touchLayout) private var touch

    /// `typed` starts the name's field filled, for a screenshot of the removal ready to go.
    init(action: DestructiveAction, typed: String = "") {
        self.action = action
        _typed = State(initialValue: typed)
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.p16) {
                header
                subject
                undo
                if action.needsTyping { confirmField }
                if let refusal { Callout(.danger, title: "Couldn’t \(action.verb.lowercased()) it", message: refusal) }
                footer
            }
            .padding(Space.p20)
        }
        .scrollBounceBehavior(.basedOnSize)
        .layer(.sheet)
        .interactiveDismissDisabled(running)
        #if os(macOS)
        .frame(minWidth: 320, idealWidth: 460, maxWidth: 460)
        .fixedSize(horizontal: false, vertical: true)
        #else
        .presentationDetents([.medium, .large])
        .presentationDragIndicator(.visible)
        .presentationBackground(Theme.sheet)
        #endif
    }

    /// The question, and what happens with it under it.
    private var header: some View {
        VStack(alignment: .leading, spacing: Space.p4) {
            Text(action.title)
                .font(Theme.heading)
                .foregroundStyle(Theme.text)
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityAddTraits(.isHeader)
            ForEach(action.consequences, id: \.self) { line in
                Text(line).font(Theme.body).foregroundStyle(Theme.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    /// What goes and where from, a fact each, each said once: the thing by its name (with its
    /// `detail`), then its scope's glyph and what removing it there reaches.
    private var subject: some View {
        VStack(spacing: 0) {
            fact(String(action.object.prefix(1)).uppercased() + String(action.object.dropFirst())) {
                VStack(alignment: touch ? .leading : .trailing, spacing: Space.p2) {
                    value(action.identity.unbroken)
                    if !action.detail.isEmpty {
                        Text(action.detail).font(Theme.meta).foregroundStyle(Theme.secondary).lineLimit(1)
                    }
                }
            }
            RowDivider()
            fact("Where") {
                HStack(alignment: .firstTextBaseline, spacing: Space.p6) {
                    Image(systemName: action.scope.symbol).imageScale(.small).foregroundStyle(Theme.secondary)
                    sentence(String(action.scope.reach.prefix(1)).uppercased() + String(action.scope.reach.dropFirst()))
                }
            }
        }
        .surface()
    }

    /// A sentence with a name in it, such as "Every machine on hub a-hub-with-a-long-name": the
    /// name moves whole to the next line when it fits on one, and breaks at its hyphens only
    /// when it is longer than a line.
    private func sentence(_ text: String) -> some View {
        let name = text.split(separator: " ").max { $0.count < $1.count }.map(String.init) ?? ""
        let alignment: Alignment = touch ? .leading : .trailing
        return ViewThatFits(in: .horizontal) {
            // Only the name's own width decides; the sentence wraps at its spaces in the rest.
            ZStack(alignment: alignment) {
                Text(name.unbroken).font(Theme.body).hidden()
                value(text.unbroken).frame(minWidth: 0, idealWidth: 0, maxWidth: .infinity, alignment: alignment)
            }
            value(text)
        }
    }

    private func value(_ text: String) -> some View {
        Text(text).font(Theme.body).foregroundStyle(Theme.text)
            .multilineTextAlignment(touch ? .leading : .trailing)
            .fixedSize(horizontal: false, vertical: true)
    }

    /// A fact, in one layout per device whatever its length: on the Mac the key, then the value
    /// at the trailing edge, wrapping in its column; in the touch layout the key above its value.
    @ViewBuilder
    private func fact<Value: View>(_ key: String, @ViewBuilder value: () -> Value) -> some View {
        if touch {
            VStack(alignment: .leading, spacing: Space.p2) {
                Text(key).font(Theme.meta).foregroundStyle(Theme.secondary)
                value()
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, Theme.cellPadding)
            .padding(.vertical, Space.p8)
        } else {
            HStack(alignment: .firstTextBaseline, spacing: Space.p12) {
                Text(key).font(Theme.body).foregroundStyle(Theme.secondary).fixedSize()
                Spacer(minLength: Space.p8)
                value()
            }
            .padding(.horizontal, Theme.cellPadding)
            .padding(.vertical, Space.p8)
            .frame(minHeight: Theme.rowHeight)
        }
    }

    /// Whether it can be undone: a red glyph and what is lost for good, or how to get it back.
    private var undo: some View {
        let irreversible = action.recovery == nil
        return HStack(alignment: .firstTextBaseline, spacing: Space.p8) {
            Image(systemName: irreversible ? "exclamationmark.triangle.fill" : "arrow.uturn.backward.circle")
                .foregroundStyle(irreversible ? Theme.danger : Theme.secondary)
            let lead = Text(irreversible ? "This can’t be undone." : "Can be undone.")
                .foregroundStyle(Theme.text).fontWeight(.medium)
            Text("\(lead) \(Text(action.recovery ?? action.irreversibleMessage))")
                .font(Theme.body)
                .foregroundStyle(Theme.secondary)
                .fixedSize(horizontal: false, vertical: true)
        }
        .accessibilityElement(children: .combine)
    }

    private var confirmField: some View {
        FormField(label: "Type \(action.identity.unbroken) to confirm") {
            TextInput(placeholder: "", text: $typed, mono: true)
                .accessibilityIdentifier("destructive-type")
                .onSubmit { if action.confirms(typed) { perform() } }
        }
    }

    /// Cancel and the removal: on the Mac push buttons at the trailing edge; in the touch layout
    /// full-width buttons, the removal on top, as an iOS sheet's.
    @ViewBuilder
    private var footer: some View {
        if touch {
            VStack(spacing: Space.p8) {
                confirmButton.controlSize(.large)
                cancelButton.controlSize(.large)
            }
            .padding(.top, Space.p4)
        } else {
            HStack(spacing: Space.p8) {
                Spacer()
                cancelButton
                confirmButton
            }
            .padding(.top, Space.p4)
        }
    }

    private var cancelButton: some View {
        Button { dismiss() } label: {
            Text("Cancel").frame(maxWidth: touch ? .infinity : nil)
        }
        .buttonStyle(.secondary)
        .keyboardShortcut(.cancelAction)
        .accessibilityIdentifier("destructive-cancel")
    }

    private var confirmButton: some View {
        Button(role: .destructive) { perform() } label: {
            Group {
                if running { ProgressView().controlSize(.small).tint(Theme.onAccent) } else { confirmLabel }
            }
            .frame(maxWidth: touch ? .infinity : nil)
        }
        .buttonStyle(.dangerSolid)
        .disabled(running || !action.confirms(typed))
        .accessibilityIdentifier("destructive-confirm")
    }

    /// The button names the scope when it fits on one line, and is only the verb when a long
    /// name would cut it; the Where fact above names the scope in full either way.
    private var confirmLabel: some View {
        ViewThatFits(in: .horizontal) {
            Text(action.confirmTitle)
            Text(action.verb)
        }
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
