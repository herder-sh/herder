#if os(macOS)
import AppKit
import Foundation
import Herder
@testable import HerderKit
import SwiftUI
import Testing

/// `$` typed into the Mac composer's text view, in a window as a session shows it: the picker
/// of the session's skills opens above the prompt, and with no skills a note says why.
@MainActor struct SkillPickerTypingTests {
    private struct Composer: View {
        let skills: [SessionSkill]
        @State var text = ""

        var body: some View {
            ComposerBox(
                text: $text, images: .constant([]), files: .constant([]), placeholder: "Ask anything", models: [],
                current: ModelCatalog.Choice(provider: "claude", model: ""), mode: .ask, running: false,
                choose: { _ in }, skills: skills, setMode: { _ in }, send: {}, stop: {}
            ) { Spacer() }
            .environment(\.focusesPrompt, false)
            .frame(width: 700)
        }
    }

    private static let skills = [
        SessionSkill(name: "review-pr", description: "Review a pull request", source: .library, path: nil),
        SessionSkill(name: "migrate-db", description: "Write a migration", source: .project, path: nil),
    ]

    @Test(arguments: [true, false])
    func typingADollarShowsThePickerOrWhyNot(withSkills: Bool) async throws {
        let host = NSHostingView(rootView: Composer(skills: withSkills ? Self.skills : []))
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 700, height: 600), styleMask: [.titled],
                              backing: .buffered, defer: false)
        window.contentView = host
        await settle(host)
        let before = host.fittingSize.height
        let editor = try #require(Self.find(ChipTextView.self, in: host))
        window.makeFirstResponder(editor)
        // As a key press goes in.
        editor.insertText("$", replacementRange: editor.selectedRange())
        await settle(host)
        let label = withSkills ? "$review-pr" : "No skills yet. Add them under Skills."
        #expect(Self.texts(in: host).contains { $0.contains(label) },
                "typing $ showed no \(label): \(Self.texts(in: host))")
        #expect(host.fittingSize.height > before + 20, "the composer did not grow for the picker")
        if let dir = ProcessInfo.processInfo.environment["HERDER_SCREENSHOT_DIR"],
           let rep = host.bitmapImageRepForCachingDisplay(in: host.bounds) {
            host.cacheDisplay(in: host.bounds, to: rep)
            try rep.representation(using: .png, properties: [:])?
                .write(to: URL(fileURLWithPath: dir).appendingPathComponent("typed-dollar-\(withSkills).png"))
        }
    }

    private func settle(_ host: NSView) async {
        for _ in 0..<5 {
            host.layoutSubtreeIfNeeded()
            try? await Task.sleep(for: .milliseconds(50))
        }
    }

    private static func find<T: NSView>(_ type: T.Type, in view: NSView) -> T? {
        if let match = view as? T { return match }
        for child in view.subviews { if let match = find(type, in: child) { return match } }
        return nil
    }

    /// The text the hosted views say to Accessibility.
    private static func texts(in host: NSView) -> [String] {
        var out: [String] = []
        func walk(_ element: Any, depth: Int) {
            guard depth < 40 else { return }
            if let element = element as? NSObject & NSAccessibilityProtocol {
                for value in [element.accessibilityLabel(), element.accessibilityValue() as? String] {
                    if let value, !value.isEmpty { out.append(value) }
                }
                for child in element.accessibilityChildren() ?? [] { walk(child, depth: depth + 1) }
            }
        }
        walk(host, depth: 0)
        return out
    }
}
#endif
