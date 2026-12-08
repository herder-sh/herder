import SwiftUI

/// The "⋯" menu at a row's, card's or header's trailing edge: the actions on one object that
/// are not its primary one. A native `Menu`, so it reads as the platform's, drawn as an
/// `IconButton`.
///
/// Order its items: open and edit first, then copy, then a `Divider` and the destructive ones
/// last with `role: .destructive`, each ending in "…" as it asks first. Name the scope in a
/// removal's title when the object could live in more than one place: "Remove from
/// trash-can-01…", "Remove from hub…".
///
/// ```swift
/// MoreMenu(help: "Actions for ops@acme.com") {
///     Button("Rename…", systemImage: "pencil") { … }
///     Divider()
///     Button("Remove from hub…", systemImage: "trash", role: .destructive) { … }
/// }
/// ```
struct MoreMenu<Items: View>: View {
    var help = "More"
    var symbol = "ellipsis"
    @ViewBuilder var items: Items

    var body: some View {
        Menu {
            items
        } label: {
            Image(systemName: symbol)
        }
        .menuStyle(.button)
        .buttonStyle(IconButtonStyle())
        .menuIndicator(.hidden)
        .fixedSize()
        .help(help)
        .accessibilityLabel(help)
    }
}

/// A menu that picks one value, drawn as a secondary button with its value and a chevron:
/// a filter, a sort, a period. A native `Picker` in a `Menu`, so it checks the current one.
struct ValueMenu<Value: Hashable, Items: View>: View {
    let title: String
    @Binding var selection: Value
    let label: String
    @ViewBuilder var items: Items

    var body: some View {
        Menu {
            Picker(title, selection: $selection) { items }
                .pickerStyle(.inline)
                .labelsHidden()
        } label: {
            HStack(spacing: Space.p6) {
                Text(label)
                Image(systemName: "chevron.up.chevron.down").imageScale(.small).foregroundStyle(Theme.tertiary)
            }
        }
        .menuStyle(.button)
        .buttonStyle(.secondary)
        .menuIndicator(.hidden)
        .fixedSize()
        .accessibilityLabel("\(title): \(label)")
    }
}
