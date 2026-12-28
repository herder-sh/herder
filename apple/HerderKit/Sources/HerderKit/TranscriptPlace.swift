import Foundation

/// Where the reader of a transcript is, by the rows they read: what keeps their place while
/// they are up the transcript and it changes above them. The scroll view keeps its offset as
/// its content changes, so whatever moves the rows above (a session's history coming in above
/// the latest page, a child's report folding the one before it, a row measured again) moved
/// what they read, or took them to the start of what came in. Plain, not observed: rows that
/// report their frames redraw nothing.
@MainActor final class TranscriptPlace {
    /// The coordinate space of the transcript's content, which the rows' frames are in.
    static let space = "transcript-content"

    /// Each laid-out row's frame in the content, by block id.
    private(set) var frames: [String: CGRect] = [:]
    /// The rows in view when the reader last was where they meant to be, by the tops of those
    /// rows in the content, top first; and the top of the view then.
    private var held: Held?
    /// A check is due once the layout under way is done.
    var checking = false
    /// Checks the reader's place: the rows moved.
    var rowsMoved: (@MainActor () -> Void)?

    /// A row was laid out at `frame`, or left the layout.
    func laid(_ id: String, _ frame: CGRect?) {
        guard frames[id] != frame else { return }
        frames[id] = frame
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

    /// Forgets the reader's place, for a jump of the app's own: the place is where it lands.
    func letGo() { held = nil }

    /// Forgets every row, for another session.
    func reset() {
        frames = [:]
        held = nil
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
