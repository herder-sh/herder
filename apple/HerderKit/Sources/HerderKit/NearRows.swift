import SwiftUI

/// The transcript's rows about a screen around the view, by block id. On the iPhone only their
/// texts are text views, to select from: one for every text of every row laid out slowed the
/// scrolling to a crawl.
@MainActor final class NearRows {
    /// Whether one row is near the view. Each its own, so that only a row that comes near, or
    /// goes far, is drawn again.
    @MainActor @Observable final class Row {
        fileprivate(set) var near: Bool
        /// It was laid out: no longer there, it is gone.
        @ObservationIgnored fileprivate var laid = false
        fileprivate init(near: Bool) { self.near = near }
    }

    private var rows: [String: Row] = [:]

    /// The row `id`: until its place is known, as near as `near` takes it to be.
    func row(_ id: String, near: @autoclosure () -> Bool) -> Row {
        if let row = rows[id] { return row }
        let row = Row(near: near())
        rows[id] = row
        return row
    }

    /// The view goes to one of `ids`: they come near ahead of it.
    func come(_ ids: some Sequence<String>) {
        for id in ids {
            if let row = rows[id], !row.near { row.near = true } else { _ = row(id, near: true) }
        }
    }

    /// The rows are at `frames`, all there are, and the view at `visible`. A row comes near within
    /// a screen of the view and goes far past two: one at the edge does not come and go as the
    /// view moves. A phone's whole screen, however little of it the keyboard leaves.
    func moved(_ frames: [String: CGRect], visible: CGRect) {
        let screen = max(visible.height, 800)
        rows = rows.filter { !$0.value.laid || frames[$0.key] != nil }
        for (id, frame) in frames {
            guard let row = rows[id] else { continue }
            let away = max(frame.minY - visible.maxY, visible.minY - frame.maxY)
            let near = away <= screen * (row.near ? 2 : 1)
            row.laid = true
            if row.near != near { row.near = near }
        }
    }
}

extension EnvironmentValues {
    /// Whether a text is near enough to the view to be selected from; see `NearRows`.
    @Entry var nearView = true
}

extension View {
    /// Tells the texts of a transcript's row whether they are near the view.
    @ViewBuilder func near(_ row: @autoclosure () -> NearRows.Row) -> some View {
        #if os(iOS)
        modifier(TellsNear(row: row()))
        #else
        self
        #endif
    }
}

#if os(iOS)
private struct TellsNear: ViewModifier {
    let row: NearRows.Row

    func body(content: Content) -> some View { content.environment(\.nearView, row.near) }
}

/// A text far from the view, as SwiftUI's own at the size its text view takes: nothing moves as
/// one takes the other's place.
struct FarText: View {
    let text: NSAttributedString
    let lineLimit: Int?

    var body: some View {
        Fitted(text: text, lineLimit: lineLimit) { Text(AttributedString(text)).lineLimit(lineLimit) }
    }

    private struct Fitted: Layout {
        /// Never changed once set.
        nonisolated(unsafe) let text: NSAttributedString
        let lineLimit: Int?

        func makeCache(subviews: Subviews) -> [CGFloat?: CGSize] { [:] }
        func updateCache(_ cache: inout [CGFloat?: CGSize], subviews: Subviews) { cache = [:] }

        func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout [CGFloat?: CGSize]) -> CGSize {
            if let size = cache[proposal.width] { return size }
            let size = fit(text, in: proposal, lineLimit: lineLimit)
            cache[proposal.width] = size
            return size
        }

        func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout [CGFloat?: CGSize]) {
            // As tall as it comes: SwiftUI's own can break its lines elsewhere, and cut the last.
            subviews.first?.place(at: bounds.origin, proposal: ProposedViewSize(width: bounds.width, height: nil))
        }
    }
}
#endif
