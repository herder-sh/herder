#if os(macOS)
import AppKit
#elseif os(iOS)
import UIKit
#endif
import Foundation

/// Where the reader of a transcript is, by the rows they read: what keeps their place while
/// they are up the transcript and it changes above them. The scroll view keeps its offset as
/// its content changes, so whatever moves the rows above (a session's history coming in above
/// the latest page, a child's report folding the one before it, a row measured again) moved
/// what they read, or took them to the start of what came in. Plain, not observed: rows that
/// report their frames redraw nothing.
@MainActor final class TranscriptPlace {
    /// Each laid-out row's frame in the content, by block id.
    private(set) var frames: [String: CGRect] = [:]
    /// The rows in view when the reader last was where they meant to be, by the tops of those
    /// rows in the content, top first; and the top of the view then.
    private var held: Held?
    /// A check is due once the layout under way is done.
    var checking = false
    /// Checks the reader's place: the rows moved.
    var rowsMoved: (@MainActor () -> Void)?

    /// The rows were laid out, at `rows`.
    func laid(_ rows: [String: CGRect]) {
        guard frames != rows else { return }
        frames = rows
        rowsMoved?()
    }

    /// Takes where the rows in `visible` are as the reader's place.
    func hold(_ visible: CGRect) {
        cameAbove = false
        let rows = frames.filter { $0.value.maxY > visible.minY && $0.value.minY < visible.maxY }
            .sorted { $0.value.minY < $1.value.minY }
            .map { (id: $0.key, top: $0.value.minY) }
        held = rows.isEmpty ? nil : Held(rows: rows, viewTop: visible.minY)
    }

    /// Under a moving reader: how far the rows they read moved in the content, where the view did
    /// not move with them. A card above that got its preview grew by 200 points. What the view
    /// moved besides is the reader's own.
    func rowsMovedUnder(_ visible: CGRect) -> CGFloat? {
        guard let held, let row = held.rows.first(where: { frames[$0.id] != nil }), let frame = frames[row.id] else { return nil }
        let rowsMoved = frame.minY - row.top
        guard abs(rowsMoved) >= 1 else { return nil }
        return abs(visible.minY - held.viewTop - rowsMoved) < abs(rowsMoved) / 2 ? nil : rowsMoved
    }

    /// The last row in view when the place was held.
    var lastRead: String? { held?.rows.last?.id }

    private struct Held {
        let rows: [(id: String, top: CGFloat)]
        let viewTop: CGFloat
    }

    /// Blocks came in above the first one since the place was held: the session's history,
    /// in above its latest page. What moves then is the content, whatever the scroll's phase
    /// says (a mouse's wheel leaves it at interacting), and the rows read go out of the layout
    /// even as the scroll view moves its offset. Not the content's height: a turn streaming at
    /// the end changes that as the reader flings, and the rows they had just left were taken
    /// as pushed away, and the view taken back to them.
    var cameAbove = false

    /// The first row laid out as a page is on its way in above it; `nil` when none is.
    var pushed: PushedRow?

    #if os(macOS)
    /// A view in the transcript's content, to find its scroll view by.
    weak var probe: NSView?
    #elseif os(iOS)
    weak var probe: UIView?
    #endif

    /// Forgets the reader's place, for a jump of the app's own: the place is where it lands.
    func letGo() {
        held = nil
        pushed = nil
    }

    /// Forgets the reader's place, for another session. Not the rows: the layout tells all of
    /// them at once, and can have told the other session's before this.
    func reset() {
        held = nil
        pushed = nil
        cameAbove = false
    }

    enum Place: Equatable {
        /// What the reader reads is where it was, or the view moved, not the rows.
        case kept
        /// The rows moved under the reader by this much down, more than the view did.
        case moved(CGFloat)
        /// The rows the reader read are no longer laid out, though the view did not move: the
        /// content came in above them. The view goes to the first, to find out where it is.
        case outOfLayout(String)
    }

    /// Where what the reader read is, with the view at `visible`.
    func place(in visible: CGRect) -> Place {
        guard let held else { return .kept }
        let viewMoved = visible.minY - held.viewTop
        guard let row = held.rows.first(where: { frames[$0.id] != nil }), let frame = frames[row.id] else {
            // Out of the layout with the view where it was, or as the content changed: the
            // scroll view keeps its offset, or goes back to the top, as rows come in above.
            return abs(viewMoved) < 1 || cameAbove ? .outOfLayout(held.rows[0].id) : .kept
        }
        // The rows stayed: the view moved, by the reader's hand or a jump.
        let rowsMoved = frame.minY - row.top
        guard abs(rowsMoved) >= 1 else { return .kept }
        let drift = rowsMoved - viewMoved
        return abs(drift) < 1 ? .kept : .moved(drift)
    }
}

/// The first row laid out, as a page of rows comes in above it: whether the view moved down with
/// it. Told again of the same layout it says the same, whichever of the rows and the view
/// reports first.
struct PushedRow {
    let id: String
    /// Its top in the content, and the content's height, before the page.
    private let top: CGFloat
    private let height: CGFloat
    /// Where the reader last had the view, by the content before the page.
    private var read: CGFloat
    /// The page is laid out.
    private(set) var landed = false
    /// And the view is with it: from then on `rowsMovedUnder` keeps the place.
    var settled: Bool { settledTop != nil }
    /// The row's top as it did. Moved since, a row above it grew.
    private var settledTop: CGFloat?

    init(id: String, top: CGFloat, height: CGFloat, offset: CGFloat) {
        self.id = id
        self.top = top
        self.height = height
        read = offset
    }

    /// With its top now at `top`, in content `height` tall with the view at `offset`: the offset
    /// for the view, if it stayed as the page came, or moved twice as far. What it moved besides,
    /// less than half the page, is the reader's own and kept.
    mutating func offsetToKeep(top now: CGFloat, height: CGFloat, offset: CGFloat) -> CGFloat? {
        let page = now - top
        guard page >= 1 else {
            // The page can show in the view's offset before it does in the rows.
            if height == self.height { read = offset }
            return nil
        }
        if let settledTop, abs(now - settledTop) >= 1 { return nil }
        landed = true
        let moved = offset - read
        if moved < page / 2 { return offset + page }
        if moved > page * 1.5 { return offset - page }
        read = offset - page
        settledTop = now
        return nil
    }
}
