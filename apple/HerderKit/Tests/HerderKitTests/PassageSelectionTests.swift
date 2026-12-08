#if os(macOS)
import AppKit
import Herder
import SwiftUI
import Testing
@testable import HerderKit

@MainActor struct PassageSelectionTests {
    @Test(arguments: [true, false])
    func onlyAssistantSelectionsOfferComments(assistant: Bool) throws {
        let comments = PassageComments()
        let quote = "second"
        comments.items = [PassageComment(message: "reply", segment: "0/text", range: NSRange(location: 6, length: 6),
                                        quote: quote, comment: "Explain")]
        var attributed = AttributedString("first second third")
        let second = attributed.range(of: "second")!
        attributed[second].backgroundColor = .yellow
        let root = TranscriptText(string: attributed)
            .environment(\.passageComments, comments)
            .environment(\.commentMessage, assistant ? "reply" : nil)
            .environment(\.commentSegment, "0")
            .environment(\.messageText, "first second third")
            .frame(width: 400, height: 100)
        let host = NSHostingView(rootView: root)
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 400, height: 100),
                              styleMask: [.borderless], backing: .buffered, defer: false)
        let scroll = NSScrollView(frame: window.contentView!.bounds)
        scroll.documentView = host
        window.contentView = scroll
        window.orderFront(nil)
        defer { window.orderOut(nil) }
        host.layoutSubtreeIfNeeded()
        RunLoop.main.run(until: Date().addingTimeInterval(0.1))
        let view = try #require(textView(in: host))
        #expect(view.isSelectable)
        #expect(!view.isEditable)
        #expect((view.textStorage?.attribute(.underlineStyle, at: 6, effectiveRange: nil) != nil) == assistant)
        #expect(view.textStorage?.attribute(.backgroundColor, at: 0, effectiveRange: nil) == nil)
        #expect(view.textStorage?.attribute(.backgroundColor, at: 6, effectiveRange: nil) as? NSColor == NSColor(Color.yellow))
        window.makeFirstResponder(view)
        view.setSelectedRange(NSRange(location: 6, length: 6))
        // The real selection delegate must enable the command synchronously.
        #expect((comments.selectionAction != nil) == assistant)
        let event = try #require(NSEvent.mouseEvent(with: .rightMouseDown, location: .zero, modifierFlags: [],
                                                  timestamp: 0, windowNumber: window.windowNumber,
                                                  context: nil, eventNumber: 0, clickCount: 1, pressure: 0))
        let menu = try #require(view.delegate?.textView?(view, menu: NSMenu(), for: event, at: 6))
        #expect(menu.items.contains { $0.title == "Comment" } == assistant)
        // Drag notifications do not mount an overlay; mouse-up does.
        #expect(window.childWindows?.isEmpty ?? true)
        let selectable = try #require(view as? CodeCopyTextView)
        selectable.updateCommentButton()
        #expect((window.childWindows?.isEmpty == false) == assistant)
        if assistant, let panel = window.childWindows?.first {
            let last = view.firstRect(forCharacterRange: NSRange(location: 11, length: 1), actualRange: nil)
            #expect(panel.frame.maxY < last.minY)
        }
        NotificationCenter.default.post(name: NSView.boundsDidChangeNotification, object: scroll.contentView)
        #expect(window.childWindows?.isEmpty ?? true)
        selectable.updateCommentButton()
        #expect((window.childWindows?.isEmpty == false) == assistant)
        view.setFrameOrigin(NSPoint(x: view.frame.minX, y: view.frame.minY + 1))
        #expect(window.childWindows?.isEmpty ?? true)
        view.setSelectedRange(NSRange(location: 5, length: 1))

        #expect(comments.selectionAction == nil)
        let blankMenu = try #require(view.delegate?.textView?(view, menu: NSMenu(), for: event, at: 5))
        #expect(!blankMenu.items.contains { $0.title == "Comment" })
        comments.remove(comments.items[0].id)
        RunLoop.main.run(until: Date().addingTimeInterval(0.1))
        #expect(view.textStorage?.attribute(.underlineStyle, at: 6, effectiveRange: nil) == nil)
    }

    @Test(arguments: [true, false])
    func onlyADrivableSessionOffersPassageComments(paired: Bool) async throws {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            throw CancellationError()
        }
        var hub = machine("hub", name: "Hub", sessions: ["01A"], hosts: [
            FleetHost(hostId: "worker", hostName: "Worker", online: false, lastSeen: "2026-01-01T00:00:00Z"),
        ])
        hub.sessions[0].hostId = "worker"
        fleet.setMachinesForTesting(paired ? [machine("worker", name: "Worker", sessions: ["01A"])] : [hub])
        var script = Script(host: paired ? "worker" : "hub")
        let quote = "Check this passage"
        let events = [script.event(created()), script.event(.turnStarted(turnId: "t")),
                      script.event(.itemAdded(item: Item(agentMessage: nil, parentCallId: nil, id: "m", turnId: "t",
                                                         body: .assistantMessage(text: quote)))),
                      script.event(.turnCompleted(turnId: "t", usage: nil))]
        fleet.applyForTesting(SessionUpdate(events: events, streaming: []), to: script.key)
        let key = script.key
        let host = NSHostingView(rootView: NavigationStack { SessionView(fleet: fleet, key: key) })
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 800, height: 600),
                              styleMask: [.borderless], backing: .buffered, defer: false)
        window.contentView = host
        window.orderFront(nil)
        defer { window.orderOut(nil) }
        func passage(in node: NSView) -> CodeCopyTextView? {
            if let view = node as? CodeCopyTextView, view.string.contains(quote) { return view }
            return node.subviews.lazy.compactMap { passage(in: $0) }.first
        }
        _ = await eventually { passage(in: host) != nil }
        let view = try #require(passage(in: host))
        #expect((view.comment != nil) == paired)
    }

    @Test(.serialized, arguments: [true, false])
    func returnAddsACommentInALongSessionAndKeepsTheTranscriptResponsive(readingEarlier: Bool) async throws {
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
            let agent = AgentMessage(senderSessionId: "child-\(index)", messageId: "m-\(index)",
                                     hopCount: 1, permissionCeiling: .ask)
            return QueuedPrompt(promptId: "q-\(index)", text: "Agent report \(index)",
                                images: 0, by: nil, agentMessage: agent)
        }
        fleet.setMachinesForTesting([worker])
        // Match the reported long-session layout: 103 blocks and a four-row queue tray.
        var events = longSession(&script, turns: 34, rounds: 3)
        events.append(script.event(.turnStarted(turnId: "active")))
        events.append(script.event(.sessionStatusChanged(status: .running, retryAt: nil)))
        let streaming = Item(agentMessage: nil, parentCallId: nil, id: "progress", turnId: "active",
                             body: .assistantMessage(text: "The retry worker reads the next report."))
        fleet.applyForTesting(SessionUpdate(events: events, streaming: [streaming]), to: key)
        #expect(fleet.session(key)?.turn == "active")
        #expect(fleet.queue(of: key).count == 10)
        let drafts = PromptDrafts(directory: directory.appendingPathComponent("drafts"))
        let draftKey = PromptDrafts.key(key)
        let comments = drafts.passageComments(for: draftKey)
        let host = NSHostingView(rootView: NavigationStack { SessionView(fleet: fleet, key: key, drafts: drafts) })
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 442, height: 619),
                              styleMask: [.titled, .resizable], backing: .buffered, defer: false)
        window.contentView = host
        window.makeKeyAndOrderFront(nil)
        defer {
            window.orderOut(nil)
            window.contentView = nil
        }
        func transcript(in node: NSView) -> NSScrollView? {
            if let scroll = node as? NSScrollView,
               (scroll.documentView?.frame.height ?? 0) > scroll.frame.height * 2 { return scroll }
            return node.subviews.lazy.compactMap { transcript(in: $0) }.first
        }
        func passage(in node: NSView) -> CodeCopyTextView? {
            if let view = node as? CodeCopyTextView, view.comment != nil,
               view.string.contains("retry worker"), !view.visibleRect.isEmpty { return view }
            return node.subviews.lazy.compactMap { passage(in: $0) }.first
        }
        _ = await eventually(within: 10) { passage(in: host) != nil }
        let initial = try #require(passage(in: host))
        if readingEarlier {
            let scroll = try #require(initial.enclosingScrollView)
            for phase in [CGScrollPhase.began, .changed, .changed, .changed, .ended] {
                let event = try #require(CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 1,
                                                 wheel1: phase == .changed ? 60 : 0, wheel2: 0, wheel3: 0))
                event.setIntegerValueField(.scrollWheelEventIsContinuous, value: 1)
                event.setIntegerValueField(.scrollWheelEventScrollPhase, value: Int64(phase.rawValue))
                scroll.scrollWheel(with: try #require(NSEvent(cgEvent: event)))
                try await Task.sleep(for: .milliseconds(16))
            }
        }
        try await Task.sleep(for: .milliseconds(300))
        let view = try #require(passage(in: host))
        let scroll = try #require(transcript(in: host))
        let originalHeight = scroll.contentView.bounds.height
        if readingEarlier {
            let document = try #require(scroll.documentView)
            #expect(document.frame.height - scroll.contentView.bounds.maxY > 30)
        }
        window.makeFirstResponder(view)
        let range = (view.string as NSString).range(of: "the retry worker reads", options: .caseInsensitive)
        view.setSelectedRange(range)
        let invoke = try #require(comments.selectionAction)
        invoke()
        func fieldEditor() -> NSTextView? {
            for editorWindow in NSApplication.shared.windows where editorWindow.isVisible {
                if let editor = editorWindow.firstResponder as? NSTextView, editor.isFieldEditor,
                   let field = editor.delegate as? NSTextField, field.placeholderString == "Add a comment…" {
                    return editor
                }
            }
            return nil
        }
        _ = await eventually(within: 4) { fieldEditor() != nil }
        let editor = try #require(fieldEditor())
        let note = "Local regression – keep this in the composer."
        editor.insertText(note, replacementRange: editor.selectedRange())
        let panel = try #require(editor.window)
        let enter = try #require(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [],
            timestamp: 0, windowNumber: panel.windowNumber, context: nil, characters: "\r",
            charactersIgnoringModifiers: "\r", isARepeat: false, keyCode: 36))
        withObservationTracking {
            _ = comments.items
        } onChange: {
            MainActor.assumeIsolated {
                #expect(!panel.isVisible, "Release the editor anchor before the chip resizes the transcript")
            }
        }
        panel.sendEvent(enter)
        #expect(await eventually(within: 5) { drafts.load(draftKey)?.comments?.first?.comment == note })
        #expect(comments.items.count == 1)
        #expect(comments.items.first?.quote.lowercased() == "the retry worker reads")
        host.layoutSubtreeIfNeeded()
        // Once controls reach their budget, chips scroll instead of consuming the transcript.
        // Keep a readable viewport whether or not this particular chip changes its height.
        #expect(scroll.contentView.bounds.height >= 100)
        #expect(scroll.contentView.bounds.height <= originalHeight + 1)
        if let directory = ProcessInfo.processInfo.environment["HERDER_SCREENSHOT_DIR"] {
            let image = try #require(host.bitmapImageRepForCachingDisplay(in: host.bounds))
            host.cacheDisplay(in: host.bounds, to: image)
            let png = try #require(image.representation(using: .png, properties: [:]))
            try png.write(to: URL(fileURLWithPath: directory).appendingPathComponent(readingEarlier ? "passage-after-return-earlier.png" : "passage-after-return-end.png"))
        }
        let offset = scroll.contentView.bounds.origin
        let clip = scroll.contentView
        clip.scroll(to: CGPoint(x: offset.x, y: offset.y > 60 ? offset.y - 60 : offset.y + 60))
        scroll.reflectScrolledClipView(clip)
        #expect(await eventually(within: 2) { abs(clip.bounds.origin.y - offset.y) > 1 })
        let added = try #require(comments.items.first)
        comments.remove(added.id)
        #expect(await eventually(within: 2) { abs(scroll.contentView.bounds.height - originalHeight) <= 1 })
    }

    private func textView(in view: NSView) -> NSTextView? {
        if let text = view as? NSTextView { return text }
        return view.subviews.lazy.compactMap { textView(in: $0) }.first
    }
}
#endif
