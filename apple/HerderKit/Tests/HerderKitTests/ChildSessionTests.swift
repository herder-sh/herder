import Foundation
import Herder
@testable import HerderKit
import Testing

struct ChildSessionTests {
    @Test func aReportIsABlockTiedToItsChildAfterTheSpawn() {
        var script = Script("01P")
        let model = script.model([
            created(task: "Lead"), .turnStarted(turnId: "t1"),
            .childSpawned(childSessionId: "01C", hostId: nil, task: "Write tests"),
            .childSpawned(childSessionId: "01D", hostId: nil, task: "Fix docs"),
            .itemAdded(item: Item(agentMessage: nil, parentCallId: nil, id: "a", turnId: "t1", body: .assistantMessage(text: "Waiting."))),
            .childReported(childSessionId: "01D", turnId: "c1", summary: "## Docs\n\nFixed the typos.\n- README"),
            .childReported(childSessionId: "01C", turnId: "c1", summary: "Tests pass."),
        ])
        let blocks = Transcript.blocks(model).filter { if case .working = $0 { false } else { true } }
        guard blocks.count == 4, case .children(_, let children) = blocks[0],
              case .report(let first) = blocks[2], case .report(let second) = blocks[3] else {
            Issue.record("unexpected blocks: \(blocks)")
            return
        }
        #expect(children.map(\.sessionId) == ["01C", "01D"])
        #expect((first.sessionId, first.turnId, first.summary) == ("01D", "c1", "## Docs\n\nFixed the typos.\n- README"))
        #expect(second.sessionId == "01C")
        #expect(!blocks.contains { if case .notice = $0 { true } else { false } })
    }

    @Test func anEarlierReportPreviewsItsFirstLinePastTheHeadings() {
        func preview(_ summary: String) -> String {
            ChildReport(id: 1, sessionId: "01C", turnId: "c1", summary: summary).preview
        }
        #expect(preview("## Docs\n\nFixed the typos.") == "Fixed the typos.")
        #expect(preview("# Done") == "Done")
        #expect(preview("\n#1922 is still a draft.\nMore.") == "#1922 is still a draft.")
        #expect(preview("Tests pass.") == "Tests pass.")
        // The inspector's moment for a report reads the same line.
        #expect(ChildReport.preview("## Backoff\n\nRetries fire at a fixed 5 s.") == "Retries fire at a fixed 5 s.")
    }

    @Test func aReportShowsWhereTheChildStandsNotThatItsTurnEnded() {
        func pr(_ number: UInt64, _ state: PrState, ci: CiStatus = .none) -> PullRequest {
            PullRequest(number: number, url: "https://github.com/acme/demo/pull/\(number)", title: "PR", headBranch: nil,
                        state: state, ci: ci, review: .none, mergeable: .clean)
        }
        // A completed turn says nothing about the task: the child's state and PR do.
        #expect(ReportStatus(progress: .done, prs: [pr(1922, .draft)], end: .completed).text == "Idle · #1922 draft")
        #expect(ReportStatus(progress: .running, prs: [], end: .completed).text == "Working")
        #expect(ReportStatus(progress: .done, prs: [pr(1921, .open, ci: .pending)], end: .completed).text
            == "Idle · #1921 CI running")
        #expect(ReportStatus(progress: .done, prs: [pr(1921, .merged)], end: .completed).text == "Idle · #1921 merged")
        // The open PR leads, newest first, and the rest count.
        #expect(ReportStatus(progress: .done, prs: [pr(10, .merged), pr(11, .open), pr(12, .open, ci: .failing)],
                             end: .completed).text == "Idle · #12 CI failing +2")
        // A failed or interrupted turn shows how it ended; a failed child does not repeat it.
        #expect(ReportStatus(progress: .failed, prs: [], end: .failed).text == "Failed")
        #expect(ReportStatus(progress: .done, prs: [], end: .interrupted).text == "Interrupted · Idle")
        #expect(ReportStatus(progress: nil, prs: [], end: .completed).text == "")
    }

    @Test func aChildIsDoneOnceATurnCompletedAndFailedWhileItsFailureStands() {
        var script = Script("01C")
        var model = script.model([created(task: "Write tests", parent: "01P")])
        #expect(model.progress == .idle)
        model.apply(SessionUpdate(events: [
            script.event(.sessionStatusChanged(status: .waitingForCapacity, retryAt: nil)),
        ], streaming: []))
        #expect(model.progress == .waiting)
        #expect(model.progress.label == "Waiting for a free slot")
        model.apply(SessionUpdate(events: [
            script.event(.sessionStatusChanged(status: .running, retryAt: nil)), script.event(.turnStarted(turnId: "c1")),
            script.event(.turnCompleted(turnId: "c1", usage: nil)), script.event(.sessionStatusChanged(status: .idle, retryAt: nil)),
        ], streaming: []))
        #expect(model.progress == .done)
        #expect(model.turnEnds["c1"] == .completed)
        model.apply(SessionUpdate(events: [
            script.event(.turnStarted(turnId: "c2")),
            script.event(.turnFailed(turnId: "c2", error: TurnError(class: .fatal, message: "boom"))),
            script.event(.sessionStatusChanged(status: .idle, retryAt: nil)),
        ], streaming: []))
        #expect(model.progress == .failed)
        #expect(model.turnEnds["c2"] == .failed)
    }

    @Test func theSpawnSummaryCountsStatesMostUrgentFirst() {
        #expect(ChildProgress.summary([.done, .running, .needsYou, .running, .failed])
            == "1 needs you · 2 running · 1 failed · 1 done")
        #expect(ChildProgress.summary([.waiting]) == "1 waiting")
        #expect(ChildProgress.summary([]) == "")
    }

    @Test func runTimeCountsTurnsAndTheRunningOne() {
        var script = Script("01C")
        // Events are a second apart: the first turn runs 1s, the second started at 6s.
        let model = script.model([
            created(task: "Write tests", parent: "01P"), .turnStarted(turnId: "c1"), .turnCompleted(turnId: "c1", usage: nil),
            .sessionStatusChanged(status: .idle, retryAt: nil), .sessionStatusChanged(status: .running, retryAt: nil),
            .turnStarted(turnId: "c2"),
        ])
        let started = Date(timeIntervalSince1970: 1_767_225_600 + 6)
        #expect(model.runTime(at: started.addingTimeInterval(10)) == 11)
    }

    private func report(_ id: UInt64, _ child: SessionId) -> ChildReport {
        ChildReport(id: id, sessionId: child, turnId: "t\(id)", summary: "Report \(id).")
    }

    @Test func eachRunOfPlainReportsIsOneLineWhereItWas() {
        let reply = TranscriptBlock.assistant(id: "a", text: "Waiting.", streaming: false)
        let reports = [report(1, "01C"), report(2, "01D"), report(3, "01C"), report(4, "01E")]
        let blocks = Transcript.quietingReports(
            [.report(reports[0]), .report(reports[1]), reply, .report(reports[2]), .report(reports[3])]) { _, _ in false }
        #expect(blocks == [.reports(id: "reports-1", Array(reports[0...1])), reply,
                           .reports(id: "reports-3", Array(reports[2...3]))])
    }

    @Test func aReportThatStandsStaysInFullAndSplitsTheRun() {
        let reports = [report(1, "01C"), report(2, "01D"), report(3, "01C"), report(4, "01E")]
        var asked: [(UInt64, Bool)] = []
        // 01D's report stands: its turn failed.
        let blocks = Transcript.quietingReports(reports.map { .report($0) }) { report, latest in
            asked.append((report.id, latest))
            return report.sessionId == "01D"
        }
        #expect(blocks == [.reports(id: "reports-1", [reports[0]]), .report(reports[1]),
                           .reports(id: "reports-3", [reports[2], reports[3]])])
        // Asked with whether it is its child's latest: 01C's first is not.
        #expect(asked.map(\.0) == [1, 2, 3, 4])
        #expect(asked.map(\.1) == [false, true, true, true])
    }

    @Test func aParentsTranscriptKeepsTheReportsItsFoldedWorkLeavesSideBySideOnOneLine() {
        var script = Script("01P")
        func item(_ id: String, _ body: ItemBody) -> EventBody {
            .itemAdded(item: Item(agentMessage: nil, parentCallId: nil, id: id, turnId: "t1", body: body))
        }
        let model = script.model([
            created(task: "Lead"), .turnStarted(turnId: "t1"),
            item("w1", .toolCall(name: "mcp__herder__wait_for", input: "{}")),
            .childReported(childSessionId: "01C", turnId: "c1", summary: "First pass."),
            item("r1", .toolResult(callId: "w1", output: "{}", isError: false)),
            item("w2", .toolCall(name: "mcp__herder__wait_for", input: "{}")),
            .childReported(childSessionId: "01C", turnId: "c2", summary: "Second pass."),
            item("r2", .toolResult(callId: "w2", output: "{}", isError: false)),
            item("a", .assistantMessage(text: "Both are on it.")),
            .turnCompleted(turnId: "t1", usage: nil),
            .childReported(childSessionId: "01C", turnId: "c3", summary: "Third pass."),
        ])
        let blocks = Transcript.quietingReports(Transcript.collapsed(model)) { _, _ in false }
        guard blocks.count == 4, case .reports(_, let earlier) = blocks[0],
              case .work = blocks[1], case .assistant = blocks[2], case .reports(_, let latest) = blocks[3] else {
            Issue.record("unexpected blocks: \(blocks)")
            return
        }
        #expect(earlier.map(\.summary) == ["First pass.", "Second pass."])
        #expect(latest.map(\.summary) == ["Third pass."])
    }
}
