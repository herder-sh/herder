import Foundation
@testable import HerderKit
import Testing

@MainActor
struct NearRowsTests {
    private let view = CGRect(x: 0, y: 5000, width: 400, height: 600)

    private func frame(_ y: CGFloat) -> CGRect { CGRect(x: 0, y: y, width: 400, height: 100) }

    @Test func onlyTheRowsAboutAScreenAroundTheViewAreNear() {
        let rows = NearRows()
        let frames = ["above": frame(4350), "in": frame(5200), "below": frame(6150), "farAbove": frame(4200), "farBelow": frame(6250)]
        for id in frames.keys { _ = rows.row(id, near: false) }
        rows.moved(frames, visible: view)
        let near = frames.keys.filter { rows.row($0, near: false).near }
        #expect(Set(near) == ["above", "in", "below"])
    }

    /// Text views built and dropped as the view moves by a line at the edge cost more than they save.
    @Test func aRowAtTheEdgeStaysNearUntilItIsWellAway() {
        let rows = NearRows()
        let row = rows.row("a", near: false)
        rows.moved(["a": frame(4350)], visible: view)
        #expect(row.near)
        rows.moved(["a": frame(4350)], visible: view.offsetBy(dx: 0, dy: 300))
        #expect(row.near)
        rows.moved(["a": frame(4350)], visible: view.offsetBy(dx: 0, dy: 900))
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
}
