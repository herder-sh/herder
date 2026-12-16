#if os(macOS)
import AppKit
import Herder
import SwiftUI
import Testing
@testable import HerderKit

/// `$` typed into a session's composer on the Mac, in the session view as the app shows it.
@MainActor struct SessionSkillPickerTests {
    @Test(arguments: [true, false])
    func typingADollarShowsThePickerInTheSessionView(withSkills: Bool) async throws {
        let directory = temporaryProfile()
        defer { try? FileManager.default.removeItem(at: directory) }
        guard case .opened(let fleet) = Profile.open(at: directory, client: "test") else {
            throw CancellationError()
        }
        var script = Script(UUID().uuidString, host: "worker")
        let key = script.key
        var worker = machine("worker", name: "Worker", sessions: [key.sessionId])
        if withSkills { worker.sessionSkills = [key.sessionId: [
            SessionSkill(name: "review-pr", description: "Review a pull request", source: .library, path: nil),
            SessionSkill(name: "migrate-db", description: "Write a migration", source: .project, path: nil),
        ]] }
        fleet.setMachinesForTesting([worker])
        fleet.applyForTesting(SessionUpdate(events: longSession(&script, turns: 6, rounds: 2), streaming: []), to: key)
        let drafts = PromptDrafts(directory: directory.appendingPathComponent("drafts"))
        let host = NSHostingView(rootView: NavigationStack { SessionView(fleet: fleet, key: key, drafts: drafts) })
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 760, height: 640),
                              styleMask: [.titled, .resizable], backing: .buffered, defer: false)
        window.contentView = host
        window.makeKeyAndOrderFront(nil)
        defer { window.orderOut(nil); window.contentView = nil }
        func views<T: NSView>(_ type: T.Type, in view: NSView) -> [T] {
            ((view as? T).map { [$0] } ?? []) + view.subviews.flatMap { views(type, in: $0) }
        }
        #expect(await eventually(within: 5) { views(ChipTextView.self, in: host).first != nil })
        let editor = try #require(views(ChipTextView.self, in: host).first)
        window.makeFirstResponder(editor)
        func transcript() -> NSScrollView? {
            views(CodeCopyTextView.self, in: host).first?.enclosingScrollView
        }
        let scroll = try #require(transcript())
        let before = scroll.contentView.bounds.height
        editor.insertText("$", replacementRange: editor.selectedRange())
        for _ in 0..<10 {
            host.layoutSubtreeIfNeeded()
            try await Task.sleep(for: .milliseconds(50))
        }
        let after = scroll.contentView.bounds.height
        if let dir = ProcessInfo.processInfo.environment["HERDER_SCREENSHOT_DIR"],
           let rep = host.bitmapImageRepForCachingDisplay(in: host.bounds) {
            host.cacheDisplay(in: host.bounds, to: rep)
            try rep.representation(using: .png, properties: [:])?
                .write(to: URL(fileURLWithPath: dir).appendingPathComponent("session-typed-dollar-\(withSkills).png"))
        }
        // The picker, or the note that there are no skills, goes in above the prompt: the
        // controls grow and the transcript gives them the room.
        #expect(after < before - 30, "the transcript kept its height \(before) → \(after): nothing showed above the prompt")
    }
}
#endif
