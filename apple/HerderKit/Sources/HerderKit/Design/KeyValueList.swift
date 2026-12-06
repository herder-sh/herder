import SwiftUI

/// Read-only facts about one object, a key per line: identifiers in an `AboutSection`, the
/// object and scope in a `DestructiveConfirmation`, a machine's OS and version. Keys are a
/// fixed column in secondary text; values in `Theme.text`, selectable, monospaced for ids.
///
/// Do: nouns as keys ("Host id", "Scope"), `—` for a value that is not known. Don't: put
/// editable settings here (those are `SettingRow`s), or sentences as values.
struct KeyValueList<Content: View>: View {
    /// The key column's width.
    var keyWidth: CGFloat = 120
    @ViewBuilder var content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: Space.p8) { content }
            .environment(\.keyWidth, keyWidth)
            .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// One line of a `KeyValueList`: the key, then the value, or a view in its place. `copyable`
/// adds a copy button for an id worth pasting elsewhere. A long value truncates in its middle
/// when `mono` (so an id keeps both ends), else at its end; its full text is in the tooltip.
/// In the touch layout the key goes above its value, which then has the whole width.
struct KeyValueRow<Value: View>: View {
    let key: String
    @ViewBuilder var value: Value
    @Environment(\.keyWidth) private var keyWidth
    @Environment(\.touchLayout) private var touch

    var body: some View {
        if touch {
            VStack(alignment: .leading, spacing: Space.p2) {
                Text(key).font(Theme.meta).foregroundStyle(Theme.secondary).lineLimit(1)
                value.frame(maxWidth: .infinity, alignment: .leading)
            }
        } else {
            HStack(alignment: .firstTextBaseline, spacing: Space.p12) {
                Text(key).font(Theme.body).foregroundStyle(Theme.secondary)
                    .lineLimit(1)
                    .frame(width: keyWidth, alignment: .leading)
                value.frame(maxWidth: .infinity, alignment: .leading)
            }
        }
    }
}

extension KeyValueRow where Value == KeyValueText {
    init(_ key: String, _ value: String, mono: Bool = false, copyable: Bool = false) {
        self.key = key
        self.value = KeyValueText(text: value, mono: mono, copyable: copyable)
    }
}

/// A `KeyValueRow`'s value as text.
struct KeyValueText: View {
    let text: String
    var mono = false
    var copyable = false

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: Space.p4) {
            Text(text.isEmpty ? "—" : text)
                .font(mono ? Theme.mono : Theme.body)
                .foregroundStyle(text.isEmpty ? Theme.tertiary : Theme.text)
                .lineLimit(1)
                .truncationMode(mono ? .middle : .tail)
                .textSelection(.enabled)
                .help(text)
            if copyable && !text.isEmpty {
                CopyButton(text: text).controlSize(.small)
            }
        }
    }
}

extension EnvironmentValues {
    @Entry var keyWidth: CGFloat = 120
}

/// A row of label and value, for read-only details: a `KeyValueRow`. New code uses
/// `KeyValueRow` in a `KeyValueList`.
struct DetailRow: View {
    let label: String
    let value: String
    var mono = false

    var body: some View {
        KeyValueRow(label, value, mono: mono)
    }
}
