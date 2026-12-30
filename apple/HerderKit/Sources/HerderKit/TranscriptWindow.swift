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

    /// How many blocks go at a time above the session's end as others come.
    private static let step = 10

    /// The least blocks laid out at the session's end, by the tens. Each costs as a turn streams:
    /// on every round SwiftUI measures them all again, and looks each through for the focus.
    private var atEnd = 3

    /// The first block laid out; `nil` for the session's last ones, as they come.
    private var first: String?
    /// How many are, from `first` on.
    private var rows = 0

    /// The blocks laid out. At the end, the last `atEnd` tens and what comes until the next is
    /// full, so that a block that comes does not take one away above it.
    func range(in blocks: [TranscriptBlock]) -> Range<Int> {
        guard let start = start(in: blocks) else {
            return max(0, (blocks.count / Self.step - atEnd) * Self.step)..<blocks.count
        }
        return start..<min(blocks.count, start + rows)
    }

    func reachesEnd(in blocks: [TranscriptBlock]) -> Bool { range(in: blocks).upperBound == blocks.count }

    /// Follows the session's end.
    mutating func followEnd() {
        first = nil
        rows = 0
    }

    /// At the session's end, lays out more above when the rows, `height` tall, come to less than
    /// two views of `view`: a tall window with short rows would show nothing over them, and a
    /// scroll up have nowhere to go until more are there.
    mutating func fill(_ height: CGFloat, view: CGFloat, in blocks: [TranscriptBlock]) {
        guard first == nil, height < 2 * view, range(in: blocks).lowerBound > 0 else { return }
        atEnd += 3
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
