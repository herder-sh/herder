#if os(macOS)
import AppKit
import Herder
import SwiftUI
import Testing
@testable import HerderKit

@MainActor struct QueuedComposerLayoutTests {
    @Test func queuedReportsAndCommentsLeaveRoomForTheTranscript() async throws {
        let directory = temporaryProfile()
        defer { try? FileManager.default.removeItem(at: directory) }
        guard case .opened(let fleet) = Profile.open(at: directory, client: "test") else {
            throw CancellationError()
        }
        var script = Script(UUID().uuidString, host: "worker")
        let key = script.key
        var worker = machine("worker", name: "Worker", sessions: [key.sessionId])
        worker.sessions[0].status = .running
        worker.sessions[0].queue = (0..<10).map { index in
            QueuedPrompt(promptId: "q-\(index)", text: "Queued report \(index)", images: 0, by: nil,
                         agentMessage: AgentMessage(senderSessionId: "child", messageId: "m-\(index)",
                                                    hopCount: 1, permissionCeiling: .ask))
        }
        fleet.setMachinesForTesting([worker])
        var events = longSession(&script, turns: 34, rounds: 3)
        events.append(script.event(.turnStarted(turnId: "active")))
        events.append(script.event(.sessionStatusChanged(status: .running, retryAt: nil)))
        fleet.applyForTesting(SessionUpdate(events: events, streaming: []), to: key)
        let drafts = PromptDrafts(directory: directory.appendingPathComponent("drafts"))
        let comments = drafts.passageComments(for: PromptDrafts.key(key))
        let host = NSHostingView(rootView: NavigationStack { SessionView(fleet: fleet, key: key, drafts: drafts) })
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 442, height: 470),
                              styleMask: [.titled, .resizable], backing: .buffered, defer: false)
        window.contentView = host
        window.makeKeyAndOrderFront(nil)
        defer { window.orderOut(nil); window.contentView = nil }
        func views<T: NSView>(_ type: T.Type, in view: NSView) -> [T] {
            ((view as? T).map { [$0] } ?? []) + view.subviews.flatMap { views(type, in: $0) }
        }
        func transcript() -> NSScrollView? {
            views(CodeCopyTextView.self, in: host).first { $0.comment != nil }?.enclosingScrollView
        }
        #expect(await eventually(within: 5) { transcript() != nil })
        let scroll = try #require(transcript())
        let before = scroll.contentView.bounds.height
        let editor = try #require(views(NSTextView.self, in: host).first { $0.isEditable && !$0.isFieldEditor })
        window.makeFirstResponder(editor)
        editor.insertText("Keep this draft", replacementRange: editor.selectedRange())
        #expect(await eventually { drafts.load(PromptDrafts.key(key))?.text == "Keep this draft" })
        comments.items = (0..<8).map { index in
            PassageComment(message: "reply-\(index)", segment: "0/text", range: NSRange(location: 0, length: 7),
                           quote: "Passage \(index)", comment: "A long note that must not displace the conversation.")
        }
        #expect(await eventually { drafts.load(PromptDrafts.key(key))?.comments?.count == 8 })
        host.layoutSubtreeIfNeeded()
        #expect(scroll.contentView.bounds.height >= 100)
        #expect(scroll.contentView.bounds.height >= before - 1)
        #expect(drafts.load(PromptDrafts.key(key))?.text == "Keep this draft")
        comments.items = []
        #expect(await eventually { drafts.load(PromptDrafts.key(key))?.comments?.isEmpty == true })
        #expect(drafts.load(PromptDrafts.key(key))?.text == "Keep this draft")
    }
}
#endif
