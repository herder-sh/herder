@testable import HerderKit
import Testing

struct TranscriptTailTests {
    private let size = TranscriptTail.size

    private func ids(_ count: Int, from first: Int = 0) -> [String] {
        (first..<first + count).map { "block-\($0)" }
    }

    @Test func aShortTranscriptIsAllTail() {
        #expect(TranscriptTail.start([], kept: nil, follows: true) == nil)
        #expect(TranscriptTail.index(of: nil, in: []) == 0)
        let few = ids(size - 1)
        #expect(TranscriptTail.start(few, kept: nil, follows: true) == "block-0")
        #expect(TranscriptTail.index(of: "block-0", in: few) == 0)
    }

    @Test func aLongTranscriptsTailIsItsNewestBlocks() {
        let all = ids(500)
        let start = TranscriptTail.start(all, kept: nil, follows: true)
        #expect(start == "block-\(500 - size)")
        #expect(TranscriptTail.index(of: start, in: all) == 500 - size)
        // Before it is kept, the newest blocks.
        #expect(TranscriptTail.index(of: nil, in: all) == 500 - size)
    }

    /// Blocks coming or earlier ones loading move nothing between the stacks: a block moved into
    /// the lazy one takes an estimated height there.
    @Test func theTailKeepsItsStartAsBlocksComeAndEarlierOnesLoad() {
        let kept = "block-\(500 - size)"
        let more = ids(500 + size - 1)
        #expect(TranscriptTail.start(more, kept: kept, follows: true) == kept)
        let earlier = ids(200, from: -200) + more
        #expect(TranscriptTail.start(earlier, kept: kept, follows: true) == kept)
        #expect(TranscriptTail.index(of: kept, in: earlier) == 700 - size)
    }

    @Test func aTailOfTwiceItsSizeStartsAgainOnlyWhileTheReaderFollowsTheEnd() {
        let kept = "block-\(500 - size)"
        let all = ids(500 + size)
        #expect(TranscriptTail.start(all, kept: kept, follows: true) == "block-500")
        // Scrolled up, the tail grows: what they read stays where it is.
        #expect(TranscriptTail.start(all, kept: kept, follows: false) == kept)
    }

    /// A turn that folds its blocks can take the tail's first one away.
    @Test func aTailWhoseStartIsGoneStartsAtTheNewestBlocks() {
        let all = ids(500)
        #expect(TranscriptTail.start(all, kept: "gone", follows: false) == "block-\(500 - size)")
        #expect(TranscriptTail.index(of: "gone", in: all) == 500 - size)
    }
}
