import Foundation
@testable import HerderKit
import Testing

@MainActor
struct NearRowsTests {
    private let view = CGRect(x: 0, y: 5000, width: 400, height: 900)

    private func frame(_ y: CGFloat) -> CGRect { CGRect(x: 0, y: y, width: 400, height: 100) }

    @Test func onlyTheRowsAboutAScreenAroundTheViewAreNear() {
        let rows = NearRows()
        let frames = ["above": frame(4050), "in": frame(5200), "below": frame(6750), "farAbove": frame(3950), "farBelow": frame(6850)]
        for id in frames.keys { _ = rows.row(id, near: false) }
        rows.moved(frames, visible: view)
        #expect(Set(frames.keys.filter { rows.row($0, near: false).near }) == ["above", "in", "below"])
    }

    /// With the keyboard up a phone shows 171 points of it, and one flick went past what was near.
    @Test func aShortViewHasAScreenAroundItToo() {
        let rows = NearRows()
        let row = rows.row("a", near: false)
        rows.moved(["a": frame(4200)], visible: CGRect(x: 0, y: 5000, width: 400, height: 171))
        #expect(row.near)
    }

    /// Text views built and dropped as the view moves by a line at the edge cost more than they save.
    @Test func aRowAtTheEdgeStaysNearUntilItIsWellAway() {
        let rows = NearRows()
        let row = rows.row("a", near: false)
        rows.moved(["a": frame(4050)], visible: view)
        #expect(row.near)
        rows.moved(["a": frame(4050)], visible: view.offsetBy(dx: 0, dy: 500))
        #expect(row.near)
        rows.moved(["a": frame(4050)], visible: view.offsetBy(dx: 0, dy: 1000))
        #expect(!row.near)
    }

    /// The end of a session is drawn as it is to be from its first moment.
    @Test func aRowIsAsNearAsItIsTakenToBeUntilItIsLaidOut() {
        let rows = NearRows()
        #expect(rows.row("last", near: true).near)
        #expect(!rows.row("first", near: false).near)
        rows.moved(["last": frame(0)], visible: view)
        #expect(!rows.row("last", near: true).near)
    }

    @Test func theRowsAJumpGoesToComeNearAheadOfIt() {
        let rows = NearRows()
        let row = rows.row("a", near: false)
        rows.come(["a", "b"])
        #expect(row.near)
        #expect(rows.row("b", near: false).near)
    }

    /// Checked between the jump and its landing, they went far again, and showed plain.
    @Test func theRowsOfAJumpStayNearUntilItLands() {
        let rows = NearRows(), start = ContinuousClock.now
        rows.come(["a"], now: start)
        let row = rows.row("a", near: false)
        rows.moved(["a": frame(0)], visible: view, now: start + .seconds(3))
        #expect(row.near)
        // Landed; then left, as any row.
        rows.moved(["a": frame(5000)], visible: view, now: start + .seconds(3))
        rows.moved(["a": frame(0)], visible: view, now: start + .seconds(4))
        #expect(!row.near)
        // A jump that never lands does not keep them.
        rows.come(["a"], now: start)
        rows.moved(["a": frame(0)], visible: view, now: start + .seconds(6))
        #expect(!row.near)
    }

    /// Another session's, or those scrolled far away: kept, they grew with every session opened.
    @Test func rowsNoLongerLaidOutAreForgotten() {
        let rows = NearRows()
        let gone = rows.row("a", near: true), coming = rows.row("b", near: true)
        rows.moved(["a": frame(5000)], visible: view)
        rows.moved(["c": frame(5000)], visible: view)
        #expect(rows.row("a", near: false) !== gone)
        // Not laid out yet: its row is drawn already, and must hear of its place.
        #expect(rows.row("b", near: false) === coming)
    }
}
