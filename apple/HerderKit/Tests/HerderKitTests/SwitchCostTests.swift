#if os(macOS)
import AppKit
import Foundation
import Herder
@testable import HerderKit
import SwiftUI
import Testing

/// What switching between two long sessions costs the main thread: the session pane shows one,
/// then the other, as picking a session in the sidebar does. Prints `herder-cost switch` lines.
@MainActor
@Suite(.serialized)
struct SwitchCostTests {
    static func cpu() -> UInt64 { clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID) }

    @Observable final class Shown { var key: SessionKey; init(_ key: SessionKey) { self.key = key } }

    struct Pane: View {
        let fleet: Fleet
        let shown: Shown
        let drafts: PromptDrafts
        var body: some View { NavigationStack { SessionView(fleet: fleet, key: shown.key, drafts: drafts) } }
    }

    @Test func betweenTwoLongSessions() async throws {
        let directory = temporaryProfile()
        defer { try? FileManager.default.removeItem(at: directory) }
        guard case .opened(let fleet) = Profile.open(at: directory, client: "test") else { throw CancellationError() }
        var keys: [SessionKey] = []
        for id in ["01SWITCHA", "01SWITCHB"] {
            var script = Script(id, host: "worker")
            fleet.applyForTesting(SessionUpdate(events: longSession(&script, turns: 100, rounds: 7), streaming: []),
                                  to: script.key)
            keys.append(script.key)
        }
        fleet.setMachinesForTesting([machine("worker", name: "Worker", sessions: keys.map(\.sessionId))])
        let shown = Shown(keys[0])
        let host = NSHostingView(rootView: Pane(fleet: fleet, shown: shown,
                                                drafts: PromptDrafts(directory: directory.appendingPathComponent("drafts"))))
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 900, height: 800), styleMask: [.titled],
                              backing: .buffered, defer: false)
        window.contentView = host
        window.orderBack(nil)
        defer { window.orderOut(nil); window.contentView = nil }
        func settle() async throws { for _ in 0..<40 { host.layoutSubtreeIfNeeded(); try await Task.sleep(for: .milliseconds(5)) } }
        try await settle()
        // The loop below with nothing switched: what settling alone costs.
        let idle = Self.cpu()
        for _ in 0..<80 {
            try await Task.sleep(for: .milliseconds(5))
            host.layoutSubtreeIfNeeded()
        }
        let settling = (Self.cpu() - idle) / 1_000_000
        let rounds = Int(ProcessInfo.processInfo.environment["HERDER_SWITCH_ROUNDS"] ?? "") ?? 8
        var costs: [UInt64] = []
        for round in 0..<rounds {
            let start = Self.cpu()
            shown.key = keys[(round + 1) % 2]
            // Everything the main thread does until it settles: the transcript is built off the
            // layout passes too. Run alone, no other test's work counts.
            for _ in 0..<80 {
                try await Task.sleep(for: .milliseconds(5))
                host.layoutSubtreeIfNeeded()
            }
            let cost = Self.cpu() - start
            costs.append(cost)
        }
        costs.sort()
        print("herder-cost switch sessions=2 events=\(fleet.session(keys[0])?.lastSeq ?? 0) "
              + "settling ms=\(settling) median ms=\(costs[costs.count / 2] / 1_000_000) max ms=\(costs.last! / 1_000_000)")
    }
}
#endif
