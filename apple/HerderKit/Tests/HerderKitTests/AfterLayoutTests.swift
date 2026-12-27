import Foundation
@testable import HerderKit
import Testing

/// A transcript that moved from inside its own layout laid out again, and moved again, until
/// iOS killed the app: what a layout asks for waits for it to be done, once a turn of the loop.
@MainActor
struct AfterLayoutTests {
    @Test func whatALayoutAsksForWaitsAndOnlyTheLastRuns() async {
        let after = AfterLayout()
        var ran: [Int] = []
        for move in 1...3 { after.run(moves: true) { ran.append(move) } }
        #expect(ran.isEmpty)
        #expect(await eventually { !ran.isEmpty })
        #expect(ran == [3])
    }

    /// The rows shifting while the move waits were taken as the reader leaving the end.
    @Test func itSaysAMoveWaitsUntilItIsMade() async {
        let after = AfterLayout()
        var ran = false
        #expect(!after.moves)
        after.run(moves: true) { ran = true }
        #expect(after.moves)
        #expect(await eventually { ran })
        #expect(!after.moves)
        after.run(moves: true) {}
        after.run(moves: false) {}
        #expect(!after.moves)
    }

    /// A move whose layout asks for the next, without end, as the transcript's did.
    @Test func aMoveThatAsksForAnotherLetsTheMainThreadGoBetween() async {
        let after = AfterLayout()
        var moves = 0
        var nested = false
        var moving = false
        func move() {
            nested = nested || moving
            moving = true
            moves += 1
            if moves < 50 { after.run(moves: true) { move() } }
            moving = false
        }
        after.run(moves: true) { move() }
        #expect(moves == 0)
        #expect(await eventually { moves == 50 })
        #expect(!nested)
    }
}
