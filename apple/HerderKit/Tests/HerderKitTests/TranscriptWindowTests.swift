import Foundation
@testable import HerderKit
import Testing

struct TranscriptWindowTests {
    private func blocks(_ ids: Range<Int>) -> [TranscriptBlock] {
        ids.map { .assistant(id: "b\($0)", text: "", streaming: false) }
    }

    @Test func atTheEndOnlyTheLastBlocksAreLaidOut() {
        let window = TranscriptWindow()
        #expect(window.range(in: []) == 0..<0)
        #expect(window.range(in: blocks(0..<89)) == 0..<89)
        #expect(window.range(in: blocks(0..<90)) == 30..<90)
        // A block that comes takes none away above it, but for one time in a page.
        #expect(window.range(in: blocks(0..<91)) == 30..<91)
        #expect(window.range(in: blocks(0..<3000)) == 2940..<3000)
        #expect(window.reachesEnd(in: blocks(0..<3000)))
    }

    /// Each block laid out costs on every round a turn streams.
    @Test func asATurnRunsFewerBlocksAreLaidOut() {
        var window = TranscriptWindow()
        window.turnRuns = true
        #expect(window.range(in: blocks(0..<35)) == 0..<35)
        #expect(window.range(in: blocks(0..<36)) == 6..<36)
        #expect(window.range(in: blocks(0..<41)) == 6..<41)
        #expect(window.range(in: blocks(0..<3000)) == 2970..<3000)
        // Back at the end of the same turn, and once it is over.
        window.hold(in: blocks(0..<3000))
        window.followEnd()
        #expect(window.range(in: blocks(0..<3000)) == 2970..<3000)
        window.turnRuns = false
        #expect(window.range(in: blocks(0..<3000)) == 2940..<3000)
        // Up the transcript a turn that starts takes none away.
        window.hold(in: blocks(0..<3000))
        window.turnRuns = true
        #expect(window.range(in: blocks(0..<3000)) == 2940..<3000)
    }

    @Test func asATurnRunsThreeViewsOfRowsAreLaidOut() {
        let all = blocks(0..<3000)
        /// The distances from the end to the tops of `count` rows `height` tall.
        func tops(_ count: Int, _ height: CGFloat) -> [CGFloat] { (1...count).map { CGFloat($0) * height } }
        var window = TranscriptWindow()
        // Before the turn starts, by the two pages there.
        window.fit(tops(60, 200), view: 500)
        #expect(window.range(in: all) == 2940..<3000)
        window.turnRuns = true
        #expect(window.range(in: all) == 2988..<3000)
        // The same rows fit as they are, and with one step less as others come.
        window.fit(tops(12, 200), view: 500)
        #expect(window.range(in: all) == 2988..<3000)
        window.fit(tops(12, 800), view: 500)
        #expect(window.range(in: all) == 2988..<3000)
        // A taller window: more until they do, and no more than two pages.
        window.fit(tops(12, 200), view: 1000)
        #expect(window.range(in: all) == 2976..<3000)
        window.fit(tops(24, 200), view: 1000)
        #expect(window.range(in: all) == 2976..<3000)
        for rows in [24, 36, 48, 60, 60] { window.fit(tops(rows, 20), view: 1000) }
        #expect(window.range(in: all) == 2940..<3000)
        // As many again when the reader is back at the end.
        window.hold(in: all)
        window.followEnd()
        #expect(window.range(in: all) == 2940..<3000)
        // Nothing laid out says nothing.
        window.fit([], view: 1000)
        window.fit(tops(3, 2000), view: 0)
        #expect(window.range(in: all) == 2940..<3000)
        // One row taller than three views; back at the end later, shorter ones may have come.
        window.fit(tops(1, 5000), view: 1000)
        #expect(window.range(in: all) == 2994..<3000)
        window.hold(in: all)
        window.followEnd()
        #expect(window.range(in: all) == 2970..<3000)
    }

    /// A row that is most of the three views goes with the next blocks: those left fill a view.
    @Test func aTallRowThatGoesLeavesTheViewFull() {
        for tall in stride(from: 4, through: 40, by: 3) {
            var window = TranscriptWindow()
            window.turnRuns = true
            var worst = CGFloat.infinity
            for count in 100..<400 {
                let all = blocks(0..<count)
                func height(_ index: Int) -> CGFloat { index % tall == 0 ? 2500 : 72 }
                let shown = window.range(in: all)
                worst = min(worst, shown.reduce(0) { $0 + height($1) })
                var top: CGFloat = 0
                window.fit(shown.reversed().map { top += height($0); return top }, view: 577)
            }
            #expect(worst >= 577, "every \(tall): \(worst)")
        }
    }

    @Test func heldNothingThatComesChangesWhatIsLaidOut() {
        var window = TranscriptWindow()
        window.hold(in: blocks(100..<200))
        let held = blocks(100..<200)[window.range(in: blocks(100..<200))].map(\.id)
        // The history comes in above, and a turn streams below.
        let grown = blocks(0..<900)
        #expect(grown[window.range(in: grown)].map(\.id) == held)
        #expect(!window.reachesEnd(in: grown))
        window.hold(in: grown)
        #expect(grown[window.range(in: grown)].map(\.id) == held)
        window.followEnd()
        #expect(window.reachesEnd(in: grown))
    }

    @Test func aReaderGoingUpGetsMoreAboveAndTheEndGoesAfter() {
        let all = blocks(0..<1000)
        var window = TranscriptWindow()
        window.hold(in: all)
        let first = window.range(in: all).lowerBound
        window.extendUp(in: all)
        #expect(window.range(in: all) == first - TranscriptWindow.page..<1000)
        for _ in 0..<50 { window.extendUp(in: all) }
        #expect(window.range(in: all) == 0..<1000)
        window.trimEnd(below: "b20", in: all)
        #expect(window.range(in: all) == 0..<TranscriptWindow.most)
        // And back down.
        window.extendDown(in: all)
        #expect(window.range(in: all) == 0..<TranscriptWindow.most + TranscriptWindow.page)
        for _ in 0..<50 { window.extendDown(in: all) }
        #expect(window.reachesEnd(in: all))
    }

    /// Read down from the session's start, and up again a little, the reader is past `most` rows.
    @Test func whatTheReaderIsAtNeverGoes() {
        let all = blocks(0..<1000)
        var window = TranscriptWindow()
        let start = window.show("b2", in: all)
        #expect(start)
        while window.range(in: all).upperBound < 700 { window.extendDown(in: all) }
        window.trimEnd(below: "b450", in: all)
        #expect(window.range(in: all) == 0..<540)
        // Trimmed again, or for a row that is not laid out, nothing more goes.
        window.trimEnd(below: "b450", in: all)
        window.trimEnd(below: "b800", in: all)
        window.trimEnd(below: "gone", in: all)
        #expect(window.range(in: all) == 0..<540)
        window.trimEnd(below: "b539", in: all)
        #expect(window.range(in: all) == 0..<540)
    }

    @Test func aJumpLaysOutWhatItGoesTo() {
        let all = blocks(0..<1000)
        var window = TranscriptWindow()
        // `#expect` cannot take a call that changes the window.
        func show(_ id: String) -> Bool { window.show(id, in: all) }
        let there = show("b999"), gone = show("gone")
        #expect(!there && !gone)
        #expect(window == TranscriptWindow())
        let middle = show("b500")
        #expect(middle)
        #expect(window.range(in: all) == 470..<560)
        let start = show("b2")
        #expect(start)
        #expect(window.range(in: all) == 0..<62)
    }

    /// A turn that ended folded the block laid out first into its row.
    @Test func aFirstBlockThatIsGoneLeavesTheEnd() {
        var window = TranscriptWindow()
        window.hold(in: blocks(0..<100))
        let folded = blocks(0..<20)
        #expect(window.range(in: folded) == 0..<20)
        window.hold(in: folded)
        #expect(window.range(in: blocks(0..<90)) == 0..<20)
    }
}
