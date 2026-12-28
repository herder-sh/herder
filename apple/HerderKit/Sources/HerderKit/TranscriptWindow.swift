import Foundation

/// The blocks the transcript lays out: a run of them around what is read, not the whole
/// session. They are in a plain stack. A lazy one prepared the rows out of view ahead of the
/// reader, and could go on preparing the same row for ever, with the app frozen until iOS
/// killed it.
struct TranscriptWindow: Equatable {
    /// How many blocks come in at a time.
    static let page = 30
    /// The most blocks kept as the reader goes up.
    static let most = 300

    /// The first block laid out; `nil` for the session's last ones, as they come.
    private var first: String?
    /// How many are, from `first` on.
    private var rows = 0

    /// The blocks laid out. At the end the run starts at a whole page, so that a block that
    /// comes does not take one away above it.
    func range(in blocks: [TranscriptBlock]) -> Range<Int> {
        if Repro.off.contains("old") { return 0..<blocks.count }
        guard let start = start(in: blocks) else {
            return max(0, (blocks.count / Self.page - 1) * Self.page)..<blocks.count
        }
        return start..<min(blocks.count, start + rows)
    }

    func reachesEnd(in blocks: [TranscriptBlock]) -> Bool { range(in: blocks).upperBound == blocks.count }

    /// Follows the session's end.
    mutating func followEnd() { self = Self() }

    /// Keeps to the blocks laid out now, whatever comes.
    mutating func hold(in blocks: [TranscriptBlock]) {
        guard start(in: blocks) == nil else { return }
        take(range(in: blocks), of: blocks)
    }

    /// Lays out a page more above. Past `most`, the last blocks go, far below the reader.
    mutating func extendUp(in blocks: [TranscriptBlock]) {
        let range = range(in: blocks)
        let start = max(0, range.lowerBound - Self.page)
        take(start..<min(range.upperBound, start + Self.most), of: blocks)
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
