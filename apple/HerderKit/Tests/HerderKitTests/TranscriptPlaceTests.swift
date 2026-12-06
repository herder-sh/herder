import Foundation
@testable import HerderKit
import Testing

@MainActor
struct TranscriptPlaceTests {
    let view = CGRect(x: 0, y: 1000, width: 400, height: 600)

    /// Two rows in view: one running in from above it, one below.
    private func reading() -> TranscriptPlace {
        let place = TranscriptPlace()
        place.laid("a", CGRect(x: 0, y: 900, width: 400, height: 300))
        place.laid("b", CGRect(x: 0, y: 1216, width: 400, height: 200))
        place.laid("far", CGRect(x: 0, y: 4000, width: 400, height: 200))
        place.hold(view, height: 6000)
        return place
    }

    @Test func theReadersOwnScrollIsTheirPlace() {
        #expect(reading().place(in: view.offsetBy(dx: 0, dy: -300), height: 6000) == .kept)
    }

    @Test func rowsThatGrewAboveTheReaderTakeTheViewWithThem() {
        let place = reading()
        place.laid("a", CGRect(x: 0, y: 1400, width: 400, height: 300))
        place.laid("b", CGRect(x: 0, y: 1716, width: 400, height: 200))
        #expect(place.place(in: view, height: 6000) == .moved(500))
        // The scroll view kept them in place itself.
        #expect(place.place(in: view.offsetBy(dx: 0, dy: 500), height: 6000) == .kept)
    }

    /// A row merged into another (a report folded into the earlier ones) leaves the next one
    /// as the place.
    @Test func aRowGoneLeavesTheNextAsThePlace() {
        let place = reading()
        place.laid("a", nil)
        place.laid("b", CGRect(x: 0, y: 1016, width: 400, height: 200))
        #expect(place.place(in: view, height: 6000) == .moved(-200))
    }

    /// The history coming in above the latest page takes the rows read far down, out of the
    /// lazy stack's layout, with the view where it was: at the start.
    @Test func rowsPushedOutOfTheLayoutAreFoundAgain() {
        let place = reading()
        place.laid("a", nil)
        place.laid("b", nil)
        #expect(place.place(in: view, height: 6000) == .outOfLayout("a"))
        // The reader's own scroll away from them, over the same content, is a new place.
        #expect(place.place(in: view.offsetBy(dx: 0, dy: 3000), height: 6000) == .kept)
        // The scroll view back at the top as the history came in is not.
        #expect(place.place(in: view.offsetBy(dx: 0, dy: -1000), height: 15000) == .outOfLayout("a"))
        place.letGo()
        #expect(place.place(in: view, height: 6000) == .kept)
    }
}
