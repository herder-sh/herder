import SwiftUI

/// A section's title over its rows or table: sentence case, with the count of what it holds
/// and, at the trailing edge, at most one small action or a `MoreMenu`. It sits on the rows'
/// content edge, never in a full-width band.
///
/// Do: "Accounts 3", and for what waits on the person `needsYou`, which counts after the
/// attention dot ("Needs you ● 1", `CountBadge`). Don't: uppercase, a subtitle explaining the section (that
/// goes in an `InfoButton` or the empty state), or more than one button.
struct SectionHeader<Trailing: View>: View {
    let title: String
    var count: Int?
    var tint = Theme.text
    /// Whether it heads what waits on the person: its count follows the attention dot.
    var needsYou = false
    @ViewBuilder var trailing: Trailing

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: Space.p6) {
            Text(title).font(Theme.title).foregroundStyle(tint).lineLimit(1)
            if let count, needsYou {
                CountBadge(count: count)
            } else if let count {
                Text("\(count)").font(Theme.meta.monospacedDigit()).foregroundStyle(Theme.tertiary)
            }
            if Trailing.self != EmptyView.self {
                Spacer(minLength: Space.p8)
                trailing.controlSize(.small)
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityAddTraits(.isHeader)
    }
}

extension SectionHeader where Trailing == EmptyView {
    init(_ title: String, count: Int? = nil, tint: Color = Theme.text, needsYou: Bool = false) {
        self.init(title: title, count: count, tint: tint, needsYou: needsYou) { EmptyView() }
    }
}

/// A `SectionHeader` by its older name, drawn the same, so every section of a page or sheet
/// has one emphasis; `tint` only where a sidebar wants it quieter. New code uses
/// `SectionHeader`.
struct SectionHeading: View {
    let title: String
    var count: Int?
    var tint: Color = Theme.text
    var needsYou = false

    var body: some View {
        SectionHeader(title, count: count, tint: tint, needsYou: needsYou)
    }
}
