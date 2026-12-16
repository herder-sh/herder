import Foundation
import Herder
import SwiftUI
@testable import HerderKit
import Testing

/// What a long session's view costs the main thread: on each round a turn streams, the fold of
/// the update, the transcript the view builds from it and what the view reads of that; and the
/// prose of each row a scroll brings into view. In the thread's CPU time, which other work on
/// the machine does not inflate. Prints its numbers as `herder-cost` lines, and fails when a
/// round takes several times what it does now.
@MainActor
struct TranscriptCostTests {
    /// A session of `turns` finished turns, each a prompt, reasoning, four tool calls with
    /// their results, prose between them and a reply; then a turn that runs.
    static func longSession(turns: Int) -> SessionModel {
        var script = Script()
        var bodies: [EventBody] = [created()]
        func item(_ id: String, _ body: ItemBody, turn: String) -> EventBody {
            .itemAdded(item: Item(agentMessage: nil, parentCallId: nil, id: id, turnId: turn, body: body))
        }
        let output = (1...40).map { "test store::journal::case_\($0) ... ok" }.joined(separator: "\n")
        for t in 1...turns {
            let turn = "t\(t)"
            bodies.append(.turnStarted(turnId: turn))
            bodies.append(item("u", .userMessage(text: "Step \(t): keep going.", attachments: []), turn: turn))
            bodies.append(item("r", .reasoning(text: prose), turn: turn))
            for c in 1...4 {
                bodies.append(item("c\(c)", .toolCall(name: "Bash", input: #"{"command":"cargo test -p herder-store \#(t)-\#(c)"}"#), turn: turn))
                bodies.append(item("o\(c)", .toolResult(callId: "c\(c)", output: output, isError: false), turn: turn))
                if c == 2 { bodies.append(item("p", .assistantMessage(text: prose), turn: turn)) }
            }
            bodies.append(item("a", .assistantMessage(text: prose + "\n\n- one `item`\n- two, see https://example.com/a/b\n"), turn: turn))
            bodies.append(.turnCompleted(turnId: turn, usage: nil))
        }
        bodies.append(.turnStarted(turnId: "live"))
        return script.model(bodies)
    }

    static let prose = String(repeating: "The change keeps `Fleet` observed per session, and **each** row redraws alone. ", count: 6)

    static func cpu() -> UInt64 { clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID) }

    static func µs(_ ns: UInt64, per count: Int) -> String { String(format: "%.0f", Double(ns) / Double(max(count, 1)) / 1000) }

    @Test func streamingRoundOfALongSession() {
        var model = Self.longSession(turns: 300)
        let rounds = 50
        var apply: UInt64 = 0, collapse: UInt64 = 0, quiet: UInt64 = 0, checkpoints: UInt64 = 0
        let box = SessionBox(model)
        var blocks: [TranscriptBlock] = []
        for round in 1...rounds {
            let text = String(repeating: "Streaming more words. ", count: round)
            let streaming = [Item(agentMessage: nil, parentCallId: nil, id: "s", turnId: "live", body: .assistantMessage(text: text))]
            var start = Self.cpu()
            model.apply(SessionUpdate(events: [], streaming: streaming))
            box.model = model
            apply += Self.cpu() - start
            start = Self.cpu()
            blocks = box.transcript(queue: [])
            collapse += Self.cpu() - start
            start = Self.cpu()
            blocks = Transcript.quietingReports(blocks) { _, _ in false }
            quiet += Self.cpu() - start
            start = Self.cpu()
            _ = Checkpoints(blocks)
            checkpoints += Self.cpu() - start
        }
        print("herder-cost round items=\(model.log.count) blocks=\(blocks.count) µs: apply=\(Self.µs(apply, per: rounds)) "
              + "collapsed=\(Self.µs(collapse, per: rounds)) quietingReports=\(Self.µs(quiet, per: rounds)) "
              + "checkpoints=\(Self.µs(checkpoints, per: rounds))")
        // Several times what it takes now, in a debug build on a busy machine: what fails is a
        // return to reading every call's input and output again on each round.
        #expect(Double(collapse) / Double(rounds) < 60_000_000, "a round rebuilt the transcript in \(Self.µs(collapse, per: rounds)) µs")
    }

    /// Each prose row a fling brings into view builds its text: drawn first, and again as a
    /// fling back brings it into view once more.
    @Test func proseOfRowsScrolledIntoView() {
        let blocks = Transcript.collapsed(Self.longSession(turns: 100)).flatMap { block -> [TranscriptBlock] in
            if case .work(let work) = block { return work.blocks }
            return [block]
        }
        var built = [UInt64](repeating: 0, count: 2), converted: UInt64 = 0, laid: UInt64 = 0, rows = 0
        for pass in 0..<2 {
            for case .assistant(_, let text, _) in blocks {
                if pass == 0 { rows += 1 }
                let view = MarkdownText(text: text)
                var start = Self.cpu()
                let grouped = MarkdownText.blocks(MarkdownText.parse(text))
                let strings = grouped.enumerated().map { index, group in
                    view.prose(MarkdownText.proseLines(group), last: index == grouped.count - 1)
                }
                built[pass] += Self.cpu() - start
                guard pass == 0 else { continue }
                for string in strings {
                    start = Self.cpu()
                    let text = TranscriptText.attributed(string, style: .body, monospaced: false, lineSpacing: 3,
                                                         color: PlatformColor(Theme.text))
                    converted += Self.cpu() - start
                    start = Self.cpu()
                    _ = text.boundingRect(with: CGSize(width: 361, height: CGFloat.greatestFiniteMagnitude),
                                          options: [.usesLineFragmentOrigin, .usesFontLeading], context: nil)
                    laid += Self.cpu() - start
                }
            }
        }
        print("herder-cost row rows=\(rows) µs: markdown first=\(Self.µs(built[0], per: rows)) again=\(Self.µs(built[1], per: rows)) "
              + "attributed=\(Self.µs(converted, per: rows)) layout=\(Self.µs(laid, per: rows))")
    }
}
