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
    /// What happens with it, a sentence each, under "What happens": "2 sessions on
    /// trash-can-01 stop."
    var consequences: [String] = []
    /// How to get it back, if it can be: "Add it again; its login stays in its config
    /// directory." Nil when it cannot be undone.
    var recovery: String?
    /// What is lost for good, in the red "This can’t be undone" callout when `recovery` is nil:
    /// "The sign-in is deleted. To use ops@acme.com again, someone has to sign in to Claude
    /// again." Nil says herder can't bring it back.
    var irreversible: String?
    /// Carries the removal out: nil once done, else the refusal to show.
    let perform: @MainActor () async -> String?

    /// Whether the user must type `identity` to confirm: when it cannot be undone, or when it
    /// reaches more than one machine.
    var needsTyping: Bool { recovery == nil || scope.isFleetWide }

    /// The red callout's message when it cannot be undone.
    var irreversibleMessage: String {
        irreversible ?? "herder can’t bring \(identity) back once it’s gone."
    }

    /// The question: "Remove Claude login ops@acme.com from hub studio?"
    var title: String { "\(verb) \(object) \(identity) \(preposition) \(scope.place)?" }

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
/// 1. the exact object, with its identity and the scope tag that tells it from a namesake;
/// 2. where it is removed from, and what that reaches ("every machine on hub studio" vs "only
///    trash-can-01");
/// 3. what happens with it, under the question;
/// 4. whether it can be undone, and how: a red glyph and what is lost for good, or how to get
///    it back.
///
/// A removal that cannot be undone or that reaches more than one machine asks the user to type
/// its name. Escape cancels and Return never removes (but in the typed name's field, once it
/// matches); the removal is a red button that names the scope again.
struct DestructiveConfirmation: View {
    let action: DestructiveAction
    @State private var typed = ""
    @State private var running = false
    @State private var refusal: String?
    @Environment(\.dismiss) private var dismiss
    @Environment(\.touchLayout) private var touch

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.p16) {
                header
                // The facts take the key-above-value layout together where any would be cut on
                // one line, as a long email on the Mac.
                ViewThatFits(in: .horizontal) {
                    subject(stacked: touch)
                    subject(stacked: true)
                }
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

    /// The object and its scope, as a group of facts. Every value is drawn alike; the scope tag
    /// is what marks a fleet-wide removal.
    private func subject(stacked: Bool) -> some View {
        VStack(spacing: 0) {
            fact(String(action.object.prefix(1)).uppercased() + String(action.object.dropFirst()), stacked: stacked) {
                VStack(alignment: stacked ? .leading : .trailing, spacing: Space.p2) {
                    // The name and its tag are one unit on one line. Stacked, the tag goes under
                    // the name, both at the leading edge, rather than cut the name.
                    if stacked {
                        ViewThatFits(in: .horizontal) {
                            HStack(spacing: Space.p8) { identity; ScopeTag(action.scope).fixedSize() }
                            VStack(alignment: .leading, spacing: Space.p4) { identity; ScopeTag(action.scope).fixedSize() }
                        }
                    } else {
                        HStack(spacing: Space.p8) { identity; ScopeTag(action.scope).fixedSize() }
                    }
                    if !action.detail.isEmpty {
                        Text(action.detail).font(Theme.meta).foregroundStyle(Theme.secondary).lineLimit(1)
                    }
                }
            }
            RowDivider()
            fact("Where", stacked: stacked) { value(action.scope.place, stacked: stacked) }
            RowDivider()
            fact("Reaches", stacked: stacked) { value(action.scope.reach, stacked: stacked) }
        }
        .surface()
    }

    private var identity: some View {
        Text(action.identity).font(Theme.body).foregroundStyle(Theme.text)
            .lineLimit(1).truncationMode(.middle)
    }

    private func value(_ text: String, stacked: Bool) -> some View {
        Text(text).font(Theme.body).foregroundStyle(Theme.text)
            .multilineTextAlignment(stacked ? .leading : .trailing)
            .fixedSize(horizontal: false, vertical: true)
    }

    /// A fact: its key, then its value. On the Mac on one line, the value at the trailing edge;
    /// `stacked` (the touch layout, or a value too long for the line) the key above its value,
    /// so the value has the whole width.
    @ViewBuilder
    private func fact<Value: View>(_ key: String, stacked: Bool, @ViewBuilder value: () -> Value) -> some View {
        if stacked {
            VStack(alignment: .leading, spacing: Space.p2) {
                Text(key).font(Theme.meta).foregroundStyle(Theme.secondary)
                value()
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, Theme.cellPadding)
            .padding(.vertical, Space.p8)
        } else {
            HStack(alignment: .firstTextBaseline, spacing: Space.p12) {
                Text(key).font(Theme.body).foregroundStyle(Theme.secondary)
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
        FormField(label: "Type \(action.identity) to confirm") {
            TextInput(placeholder: action.identity, text: $typed, mono: true)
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
                if running { ProgressView().controlSize(.small).tint(Theme.onAccent) } else { Text(action.confirmTitle) }
            }
            .frame(maxWidth: touch ? .infinity : nil)
        }
        .buttonStyle(.dangerSolid)
        .disabled(running || !action.confirms(typed))
        .accessibilityIdentifier("destructive-confirm")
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
