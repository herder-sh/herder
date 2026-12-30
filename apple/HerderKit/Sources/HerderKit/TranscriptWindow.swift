import Foundation

/// The blocks the transcript lays out: a run of them around what is read, not the whole
/// session. They are in a plain stack. A lazy one prepared the rows out of view ahead of the
/// reader, and could go on preparing the same row for ever, with the app frozen until iOS
/// killed it.
struct TranscriptWindow: Equatable {
    /// How many blocks come in at a time.
    static let page = 30
    /// The most blocks kept once the reader stands still up the transcript.
    static let most = 300

    /// How many blocks go at a time above the session's end as a turn streams.
    private static let step = 6

    /// A turn runs. The blocks at the session's end are fewer then: on every round that comes
    /// SwiftUI measures them all again, and looks each through for the focus.
    var turnRuns = false
    /// The least of them laid out then, by the `step`; see `fit`.
    private var steps = 5

    /// The first block laid out; `nil` for the session's last ones, as they come.
    private var first: String?
    /// How many are, from `first` on.
    private var rows = 0

    /// The blocks laid out. At the end, the last two pages and what comes until the next is full,
    /// so that a block that comes does not take one away above it; as a turn runs, the last `steps`.
    func range(in blocks: [TranscriptBlock]) -> Range<Int> {
        guard let start = start(in: blocks) else {
            let start = turnRuns ? (blocks.count / Self.step - steps) * Self.step : (blocks.count / Self.page - 2) * Self.page
            return max(0, start)..<blocks.count
        }
        return start..<min(blocks.count, start + rows)
    }

    func reachesEnd(in blocks: [TranscriptBlock]) -> Bool { range(in: blocks).upperBound == blocks.count }

    /// Follows the session's end, with as many blocks as at first: those that came since the
    /// reader left it may be shorter.
    mutating func followEnd() {
        first = nil
        rows = 0
        steps = max(steps, Self().steps)
    }

    /// How many blocks the end of a turn that runs needs: those of the last three views, one in
    /// view and two for a scroll up until more are there. `tops` are the laid-out rows' distances
    /// from the end's bottom to their tops, the last row's first; `view` is the view's height.
    /// Three to spare: a tall row can be most of those views, and goes as the next blocks come,
    /// before the rows left are looked at. Never more than two pages, as when none runs.
    mutating func fit(_ tops: some Collection<CGFloat>, view: CGFloat) {
        guard view > 0, !tops.isEmpty else { return }
        let rows = tops.enumerated().first { $0.element >= 3 * view }.map { $0.offset + 1 } ?? tops.count + Self.step
        let needed = min(max(1, (rows + 3 + Self.step - 1) / Self.step), 2 * Self.page / Self.step)
        // Not down by one: rows of other heights that come would have it go to and fro.
        if needed > steps || needed < steps - 1 { steps = needed }
    }

    /// Keeps to the blocks laid out now, whatever comes.
    mutating func hold(in blocks: [TranscriptBlock]) {
        guard start(in: blocks) == nil else { return }
        take(range(in: blocks), of: blocks)
    }

    /// Lays out a page more above. None go below at once: the view keeps its distance from the
    /// end as they come, which would move the reader by the height of those that went.
    mutating func extendUp(in blocks: [TranscriptBlock]) {
        let range = range(in: blocks)
        take(max(0, range.lowerBound - Self.page)..<range.upperBound, of: blocks)
    }

    /// Past `most`, lets the last blocks go, but none within three pages below `id`, the last
    /// one the reader sees: read down to, it can be past `most` itself.
    mutating func trimEnd(below id: String, in blocks: [TranscriptBlock]) {
        let range = range(in: blocks)
        guard let read = blocks.firstIndex(where: { $0.id == id }), range.contains(read) else { return }
        let end = max(range.lowerBound + Self.most, read + 3 * Self.page)
        take(range.lowerBound..<min(range.upperBound, end), of: blocks)
    }

    /// Lays out a page more below.
    mutating func extendDown(in blocks: [TranscriptBlock]) {
        let range = range(in: blocks)
        take(range.lowerBound..<min(blocks.count, range.upperBound + Self.page), of: blocks)
    }

    /// Lays out the block `id` and those around it. Whether it was not laid out before.
    mutating func show(_ id: String, in blocks: [TranscriptBlock]) -> Bool {
        guard let index = blocks.firstIndex(where: { $0.id == id }), !range(in: blocks).contains(index) else { return false }
        take(max(0, index - Self.page)..<min(blocks.count, index + 2 * Self.page), of: blocks)
        return true
    }

    private mutating func take(_ range: Range<Int>, of blocks: [TranscriptBlock]) {
        guard !range.isEmpty else { return }
        first = blocks[range.lowerBound].id
        rows = range.count
    }

    private func start(in blocks: [TranscriptBlock]) -> Int? {
        first.flatMap { first in blocks.firstIndex { $0.id == first } }
    }
}
