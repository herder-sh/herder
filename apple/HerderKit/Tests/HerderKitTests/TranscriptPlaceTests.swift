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
}
