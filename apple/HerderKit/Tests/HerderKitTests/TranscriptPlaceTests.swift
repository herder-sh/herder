import Foundation
@testable import HerderKit
import Testing

@MainActor
struct TranscriptPlaceTests {
    let view = CGRect(x: 0, y: 1000, width: 400, height: 600)
    /// Where a row out of view is.
    private static let far = CGRect(x: 0, y: 4000, width: 400, height: 200)

    /// Two rows in view: one running in from above it, one below.
    private func reading() -> TranscriptPlace {
        let place = TranscriptPlace()
        place.laid([
            "a": CGRect(x: 0, y: 900, width: 400, height: 300),
            "b": CGRect(x: 0, y: 1216, width: 400, height: 200),
            "far": Self.far,
        ])
        place.hold(view)
        return place
    }

    @Test func theReadersOwnScrollIsTheirPlace() {
        #expect(reading().place(in: view.offsetBy(dx: 0, dy: -300)) == .kept)
    }

    @Test func rowsThatGrewAboveTheReaderTakeTheViewWithThem() {
        let place = reading()
        place.laid([
            "a": CGRect(x: 0, y: 1400, width: 400, height: 300),
            "b": CGRect(x: 0, y: 1716, width: 400, height: 200),
            "far": Self.far,
        ])
        #expect(place.place(in: view) == .moved(500))
        // The scroll view kept them in place itself.
        #expect(place.place(in: view.offsetBy(dx: 0, dy: 500)) == .kept)
    }

    /// A row merged into another (a report folded into the earlier ones) leaves the next one
    /// as the place.
    @Test func aRowGoneLeavesTheNextAsThePlace() {
        let place = reading()
        place.laid(["b": CGRect(x: 0, y: 1016, width: 400, height: 200), "far": Self.far])
        #expect(place.place(in: view) == .moved(-200))
    }

    /// The history coming in above the latest page takes the rows read far down, out of the
    /// lazy stack's layout, with the view where it was: at the start.
    @Test func rowsPushedOutOfTheLayoutAreFoundAgain() {
        let place = reading()
        place.laid(["far": Self.far])
        #expect(place.place(in: view) == .outOfLayout("a"))
        // The reader's own scroll away from them, over the same content, is a new place.
        #expect(place.place(in: view.offsetBy(dx: 0, dy: 3000)) == .kept)
        // The scroll view back at the top as the history came in above is not their scroll.
        place.cameAbove = true
        #expect(place.place(in: view.offsetBy(dx: 0, dy: -1000)) == .outOfLayout("a"))
        place.letGo()
        #expect(place.place(in: view) == .kept)
    }

    /// The other session's rows can be laid out before the reader's place in the last is dropped.
    @Test func anotherSessionsRowsOutliveTheReset() {
        let place = reading()
        place.laid(["c": CGRect(x: 0, y: 1000, width: 400, height: 300)])
        place.reset()
        #expect(place.place(in: view) == .kept)
        place.hold(view)
        place.laid(["c": CGRect(x: 0, y: 1200, width: 400, height: 300)])
        #expect(place.place(in: view) == .moved(200))
    }

    /// A flick at 300, going up 60 a frame, as a page of 2,000 comes in above 5,000 points.
    @Test func aViewThatStayedAsAPageCameInAboveMovesWithTheRows() {
        var row = PushedRow(id: "a", top: 0, height: 5000, offset: 300)
        #expect(row.offsetToKeep(top: 0, height: 5000, offset: 240) == nil)
        #expect(!row.landed)
        // What the flick moved meanwhile is kept, as often as it is asked.
        #expect(row.offsetToKeep(top: 2000, height: 7000, offset: 180) == 2180)
        #expect(row.landed)
        #expect(row.offsetToKeep(top: 2000, height: 7000, offset: 180) == 2180)
        // There, the flick goes on; put back to where it was, it is moved again.
        #expect(!row.settled)
        #expect(row.offsetToKeep(top: 2000, height: 7000, offset: 2120) == nil)
        #expect(row.settled)
        #expect(row.offsetToKeep(top: 2000, height: 7000, offset: 60) == 2060)
        // A card above grew by 200 since: the place in view is what keeps that, not this too.
        #expect(row.offsetToKeep(top: 2200, height: 7200, offset: 60) == nil)
    }

    @Test func aViewThatMovedWithTheRowsIsLeft() {
        var row = PushedRow(id: "a", top: 0, height: 5000, offset: 300)
        // The view tells of its move before the rows do of theirs.
        #expect(row.offsetToKeep(top: 0, height: 7000, offset: 2240) == nil)
        #expect(row.offsetToKeep(top: 2000, height: 7000, offset: 2240) == nil)
        // Moved twice over, it goes back.
        #expect(row.offsetToKeep(top: 2000, height: 7000, offset: 4180) == 2180)
    }

    /// A card above the reader got its preview as a flick went up 60 a frame.
    @Test func aCardThatGrowsAboveAMovingReaderTakesTheViewWithIt() {
        let place = reading()
        let flicked = view.offsetBy(dx: 0, dy: -60)
        #expect(place.rowsMovedUnder(flicked) == nil)
        place.laid([
            "a": CGRect(x: 0, y: 1100, width: 400, height: 300),
            "b": CGRect(x: 0, y: 1416, width: 400, height: 200),
            "far": Self.far,
        ])
        #expect(place.rowsMovedUnder(flicked) == 200)
        // The view moved with them already.
        #expect(place.rowsMovedUnder(flicked.offsetBy(dx: 0, dy: 200)) == nil)
        // Held there, it is not moved again.
        place.hold(flicked)
        #expect(place.rowsMovedUnder(flicked) == nil)
    }

    @Test func aJumpDropsThePushedRow() {
        let place = TranscriptPlace()
        place.pushed = PushedRow(id: "a", top: 0, height: 5000, offset: 300)
        place.letGo()
        #expect(place.pushed == nil)
    }
}
