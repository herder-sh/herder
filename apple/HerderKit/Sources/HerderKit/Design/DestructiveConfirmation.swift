import SwiftUI

/// What a destructive action asks before it runs, the same everywhere: the exact object, where
/// it goes from, what is lost for good and what is kept, in plain words, and a button that names
/// the action. A change that cannot be undone and reaches every machine asks for the object's
/// name typed first.
struct DestructiveConfirmation: Equatable {
    /// The question, naming the object: "Delete the hub login sam@example.com?"
    let title: String
    /// Where it goes from: "From the hub home-hub, so from every machine that uses it."
    let scope: String
    /// What is lost for good and what is kept.
    let consequence: String
    /// The button: the action and its object, "Delete hub login".
    let action: String
    /// What to type before the button works, for what cannot be undone across the fleet.
    var typed: String?
    /// Why the action cannot run now, such as its machine being offline; the button stays off.
    var unavailable: String?

    /// Whether `text` is what has to be typed; true when nothing has to be.
    func confirms(_ text: String) -> Bool {
        guard let typed else { return true }
        return text.trimmingCharacters(in: .whitespacesAndNewlines).caseInsensitiveCompare(typed) == .orderedSame
    }

    /// The object as a person tells it apart: its email or name, with its label beside it when
    /// the label says more, "sam@example.com (Work)".
    static func identity(_ name: String, label: String?) -> String {
        guard let label, !label.isEmpty, label.caseInsensitiveCompare(name) != .orderedSame else { return name }
        return "\(name) (\(label))"
    }
}

/// A `DestructiveConfirmation` as a small sheet: the question, where, what is lost, the name to
/// type when one is asked for, then Cancel and the action.
struct DestructiveConfirmationView: View {
    let confirmation: DestructiveConfirmation
    let confirm: () -> Void
    var cancel: (() -> Void)?
    @State private var typed = ""
    @Environment(\.dismiss) private var dismiss

    init(_ confirmation: DestructiveConfirmation, typed: String = "", cancel: (() -> Void)? = nil,
         confirm: @escaping () -> Void) {
        self.confirmation = confirmation
        self.cancel = cancel
        self.confirm = confirm
        _typed = State(initialValue: typed)
    }

    private var ready: Bool { confirmation.unavailable == nil && confirmation.confirms(typed) }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(confirmation.title)
                .font(.title3.weight(.bold)).foregroundStyle(Theme.text)
                .fixedSize(horizontal: false, vertical: true)
            VStack(alignment: .leading, spacing: 8) {
                Text(confirmation.scope).foregroundStyle(Theme.text)
                    .accessibilityIdentifier("destructive-scope")
                Text(confirmation.consequence).foregroundStyle(Theme.secondary)
            }
            .font(.subheadline)
            .fixedSize(horizontal: false, vertical: true)
            if let name = confirmation.typed {
                VStack(alignment: .leading, spacing: 6) {
                    Text("To confirm, type \(Text(name).bold())")
                        .font(.footnote).foregroundStyle(Theme.secondary)
                    InputBox(placeholder: name, text: $typed, mono: true)
                        .accessibilityIdentifier("destructive-typed")
                        .onSubmit { if ready { run() } }
                }
            }
            if let unavailable = confirmation.unavailable {
                Text(unavailable).font(.footnote).foregroundStyle(Theme.failure)
            }
            HStack(spacing: 10) {
                Spacer()
                Button("Cancel") { close() }
                    .buttonStyle(.plain)
                    .font(.subheadline.weight(.semibold)).foregroundStyle(Theme.text)
                    .padding(.horizontal, 14).frame(height: 34)
                    .background(Theme.raised, in: .rect(cornerRadius: 8))
                    .keyboardShortcut(.cancelAction)
                Button(confirmation.action, role: .destructive) { run() }
                    .buttonStyle(.plain)
                    .font(.subheadline.weight(.semibold)).foregroundStyle(.white)
                    .padding(.horizontal, 14).frame(height: 34)
                    .background(Theme.danger.opacity(ready ? 1 : 0.35), in: .rect(cornerRadius: 8))
                    .disabled(!ready)
                    .accessibilityIdentifier("destructive-confirm")
            }
            .padding(.top, 4)
        }
        .padding(20)
        #if os(macOS)
        .frame(width: 440, alignment: .leading)
        #endif
        .layer(.sheet)
        #if os(iOS)
        .presentationDetents([.medium])
        .presentationBackground(Theme.sheet)
        #endif
        .preferredColorScheme(.dark)
    }

    private func close() {
        if let cancel { cancel() } else { dismiss() }
    }

    private func run() {
        close()
        confirm()
    }
}

extension View {
    /// Asks `confirmation` while `isPresented`, and runs `perform` once confirmed.
    func destructiveConfirmation(isPresented: Binding<Bool>, _ confirmation: @autoclosure @escaping () -> DestructiveConfirmation,
                                 perform: @escaping () -> Void) -> some View {
        sheet(isPresented: isPresented) {
            DestructiveConfirmationView(confirmation(), confirm: perform)
        }
    }

    /// Asks the confirmation for `item` while there is one, and runs `perform` on it once
    /// confirmed; either way clears it.
    func destructiveConfirmation<Item>(item: Binding<Item?>, _ confirmation: @escaping (Item) -> DestructiveConfirmation,
                                       perform: @escaping (Item) -> Void) -> some View {
        sheet(isPresented: Binding(get: { item.wrappedValue != nil }, set: { if !$0 { item.wrappedValue = nil } })) {
            if let value = item.wrappedValue {
                DestructiveConfirmationView(confirmation(value)) { perform(value) }
            }
        }
    }
}
