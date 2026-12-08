#if os(macOS)
import AppKit
import Foundation
@testable import HerderKit
import SwiftUI
import Testing

@MainActor struct PassageCommentScreenshotTests {
    @Test(arguments: [false, true], [390.0, 680.0])
    func pendingComments(dark: Bool, width: Double) throws {
        let comments = PassageComments()
        let quote = "Keep the original passage in the prompt."
        comments.items = [PassageComment(message: "reply", segment: "0/text",
                                        range: NSRange(location: 0, length: quote.utf16.count),
                                        quote: quote, comment: "Please add a test for this.")]
        let content = VStack(alignment: .leading, spacing: 16) {
            MarkdownText(text: quote + "\n\nThe chip can shorten a long quote without losing its contents.")
                .environment(\.commentMessage, "reply")
            PassageCommentField(quote: quote, submit: { _ in }, cancel: {})
            ComposerBox(text: .constant("Please revise the explanation."), images: .constant([]), files: .constant([]),
                        placeholder: "Ask for changes", models: [],
                        current: ModelCatalog.Choice(provider: "claude", model: ""), mode: nil, running: false,
                        choose: { _ in }, setMode: { _ in }, send: {}, stop: {}) {
                Text("Local draft")
            }
            .environment(\.focusesPrompt, false)
        }
        .padding(16).frame(width: width, height: 560, alignment: .topLeading)
        .background(Theme.canvas)
        .environment(\.passageComments, comments)
        .environment(\.colorScheme, dark ? .dark : .light)
        let host = NSHostingView(rootView: content)
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: width, height: 560),
                              styleMask: [.borderless], backing: .buffered, defer: false)
        window.contentView = host
        window.orderFront(nil)
        defer { window.orderOut(nil) }
        host.layoutSubtreeIfNeeded()
        RunLoop.main.run(until: Date().addingTimeInterval(0.2))
        let rep = try #require(host.bitmapImageRepForCachingDisplay(in: host.bounds))
        host.cacheDisplay(in: host.bounds, to: rep)
        let png = try #require(rep.representation(using: .png, properties: [:]))
        let name = "passage-comments-\(Int(width))-\(dark ? "dark" : "light").png"
        Attachment.record(png, named: name)
        if let dir = ProcessInfo.processInfo.environment["HERDER_SCREENSHOT_DIR"] {
            try png.write(to: URL(fileURLWithPath: dir).appendingPathComponent(name))
        }
    }
    @Test(arguments: [false, true])
    func selectionOverlay(multiline: Bool) throws {
        let quote = multiline ? "Select this first line, then the second line, and keep selecting until the last line." : "One selected line."
        let comments = PassageComments()
        let content = VStack(alignment: .leading, spacing: 20) {
            Text(multiline ? "Comment after the last selected line" : "Comment outside a one-line text view")
                .font(Theme.meta).foregroundStyle(Theme.secondary)
            TranscriptText(quote)
                .environment(\.commentMessage, "reply")
                .environment(\.passageComments, comments)
            Spacer()
        }
        .padding(24).frame(width: 360, height: 240, alignment: .topLeading)
        .background(Theme.canvas).environment(\.colorScheme, .dark)
        let host = NSHostingView(rootView: content)
        let window = NSWindow(contentRect: NSRect(x: 100, y: 100, width: 360, height: 240),
                              styleMask: [.borderless], backing: .buffered, defer: false)
        window.appearance = NSAppearance(named: .darkAqua)
        window.contentView = host
        window.orderFront(nil)
        defer { window.orderOut(nil) }
        host.layoutSubtreeIfNeeded()
        RunLoop.main.run(until: Date().addingTimeInterval(0.1))
        func find(_ view: NSView) -> CodeCopyTextView? {
            if let text = view as? CodeCopyTextView { return text }
            return view.subviews.lazy.compactMap { find($0) }.first
        }
        let text = try #require(find(host))
        window.makeFirstResponder(text)
        text.setSelectedRange(NSRange(location: 0, length: quote.utf16.count))
        text.updateCommentButton()
        let panel = try #require(window.childWindows?.first)
        let badge = try #require(panel.contentView)
        badge.layoutSubtreeIfNeeded()
        let last = text.firstRect(forCharacterRange: NSRange(location: quote.utf16.count - 1, length: 1), actualRange: nil)
        #expect(panel.frame.maxY < last.minY)
        #expect(badge.hitTest(NSPoint(x: badge.bounds.midX, y: badge.bounds.midY)) != nil)
        // Snapshot the real parent and its child overlay at their window coordinates.
        let bitmap = try #require(host.bitmapImageRepForCachingDisplay(in: host.bounds))
        host.cacheDisplay(in: host.bounds, to: bitmap)
        let overlay = try #require(badge.bitmapImageRepForCachingDisplay(in: badge.bounds))
        badge.cacheDisplay(in: badge.bounds, to: overlay)
        let snapshot = NSImage(size: host.bounds.size)
        snapshot.lockFocus()
        bitmap.draw(in: host.bounds)
        var overlayRect = host.convert(window.convertFromScreen(panel.frame), from: nil)
        if host.isFlipped { overlayRect.origin.y = host.bounds.height - overlayRect.maxY }
        overlay.draw(in: overlayRect)
        snapshot.unlockFocus()
        let data = try #require(snapshot.tiffRepresentation)
        let png = try #require(NSBitmapImageRep(data: data)?.representation(using: .png, properties: [:]))
        let name = "passage-comments-mac-\(multiline ? "multiline" : "one-line").png"
        Attachment.record(png, named: name)
        if let dir = ProcessInfo.processInfo.environment["HERDER_SCREENSHOT_DIR"] {
            try png.write(to: URL(fileURLWithPath: dir).appendingPathComponent(name))
        }
        text.hideCommentButton()
    }

}
#endif
