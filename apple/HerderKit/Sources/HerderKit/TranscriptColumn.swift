import SwiftUI

/// The transcript's rows under each other, each measured once a width. Tells the reader's `place`
/// where they all are in one go: a geometry report on each row slowed the scrolling.
struct TranscriptColumn: Layout {
    let place: TranscriptPlace

    /// The id of the block a row shows.
    struct Row: LayoutValueKey { static let defaultValue: String? = nil }

    struct Cache {
        var width: CGFloat?
        var heights: [CGFloat] = []
    }

    func makeCache(subviews: Subviews) -> Cache { Cache() }
    func updateCache(_ cache: inout Cache, subviews: Subviews) { cache = Cache() }

    private func measure(_ width: CGFloat?, _ subviews: Subviews, _ cache: inout Cache) {
        guard cache.width != width || cache.heights.count != subviews.count else { return }
        cache.heights = subviews.map { $0.sizeThatFits(ProposedViewSize(width: width, height: nil)).height }
        cache.width = width
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout Cache) -> CGSize {
        let width = proposal.width.flatMap { $0.isFinite ? $0 : nil }
        measure(width, subviews, &cache)
        return CGSize(width: width ?? 0, height: cache.heights.reduce(0, +) + CGFloat(max(subviews.count - 1, 0)) * Space.p16)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout Cache) {
        measure(bounds.width, subviews, &cache)
        var y = bounds.minY
        var rows: [String: CGRect] = [:]
        for (index, row) in subviews.enumerated() {
            let height = cache.heights[index]
            row.place(at: CGPoint(x: bounds.minX, y: y), anchor: .topLeading, proposal: ProposedViewSize(width: bounds.width, height: nil))
            if let id = row[Row.self] {
                rows[id] = CGRect(x: 0, y: y - bounds.minY + SessionColumn.transcriptMargin, width: bounds.width, height: height)
            }
            y += height + Space.p16
        }
        // SwiftUI may lay out off the main thread.
        let place = place
        if Thread.isMainThread {
            MainActor.assumeIsolated { place.laid(rows) }
        } else {
            DispatchQueue.main.async { place.laid(rows) }
        }
    }

    // None: asked for one, SwiftUI goes through every row for it.
    func explicitAlignment(of guide: HorizontalAlignment, in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout Cache) -> CGFloat? { nil }
    func explicitAlignment(of guide: VerticalAlignment, in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout Cache) -> CGFloat? { nil }
}
