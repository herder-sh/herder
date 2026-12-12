#if os(macOS)
import AppKit
import Foundation
@testable import HerderKit
import SwiftUI
import Testing

/// The composer's bottom row: attach leads it, the mic sits by Send, so a thumb reaching for
/// one never lands on the other. Laid out in a window at an iPhone's width with its 44 pt hit
/// areas, and at a Mac's. With `HERDER_SCREENSHOT_DIR` set, also writes each composer there:
/// empty, with text, and during a turn with Stop.
@MainActor struct ComposerLayoutTests {
    private struct Width {
        let name: String
        let points: CGFloat
        let hit: CGFloat
    }

    private static let model = ModelCatalog.Choice(provider: "claude", model: "claude-opus-4-5")
    private static let widths = [Width(name: "iphone", points: 393, hit: 44), Width(name: "mac", points: 760, hit: 0)]

    @Test(arguments: [("", false, "send"), ("Fix the flaky test", false, "send"), ("", true, "stop")])
    func attachLeadsTheRowAndTheMicSitsBySend(text: String, running: Bool, send: String) async throws {
        for width in Self.widths {
            let frames = try await layOut(text: text, running: running, width: width).frames
            let attach = try #require(frames["attach"], "no attach in \(frames.keys.sorted())")
            let model = try #require(frames["model"], "no model menu in \(frames.keys.sorted())")
            let language = try #require(frames["dictation-language"])
            let mic = try #require(frames["dictate"], "no mic in \(frames.keys.sorted())")
            let sendButton = try #require(frames[send], "no \(send) in \(frames.keys.sorted())")
            let what = "\(width.name), \(text.isEmpty ? "empty" : "text"), \(running ? "running" : "idle")"
            // Attach leads the row; nothing of the row sits left of it.
            #expect(attach.maxX <= model.minX, "\(what): attach \(attach) is not left of the model menu \(model)")
            #expect(frames.filter { $0.key != "attach" && $0.key != "dictation-language" }.values.allSatisfy { $0.minX >= attach.maxX - 0.5 },
                    "\(what): a control sits left of attach in \(frames)")
            #expect(language.minY >= mic.maxY, "\(what): the language picker is outside the footer")
            #expect(language.width >= width.hit && language.height >= width.hit)
            // The mic is Send's neighbour, on the far side of the row from attach.
            #expect(mic.maxX <= sendButton.minX && sendButton.minX - mic.maxX < 12,
                    "\(what): the mic \(mic) is not next to \(send) \(sendButton)")
            #expect(mic.minX - attach.maxX > 100, "\(what): attach \(attach) and the mic \(mic) are close")
            #expect(attach.width >= width.hit && attach.height >= width.hit, "\(what): attach is \(attach.size)")
            // The model's name reads whole: permissions wait in its menu, not in the row.
            let ideal = NSHostingController(rootView: ModelPicker(groups: [], current: Self.model, choose: { _ in })
                .environment(\.minimumHitSize, width.hit)).sizeThatFits(in: CGSize(width: 1000, height: 200)).width
            #expect(model.width >= ideal - 1, "\(what): the model menu \(model.width) is narrower than its name \(ideal)")
        }
    }

    @Test func drawsTheComposer() async throws {
        guard let dir = ProcessInfo.processInfo.environment["HERDER_SCREENSHOT_DIR"] else { return }
        for width in Self.widths {
            for (text, running, state) in [("", false, "empty"), ("Fix the flaky test", false, "text"), ("", true, "stop")] {
                let host = try await layOut(text: text, running: running, width: width).host
                let rep = try #require(host.bitmapImageRepForCachingDisplay(in: host.bounds))
                host.cacheDisplay(in: host.bounds, to: rep)
                let png = try #require(rep.representation(using: .png, properties: [:]))
                try png.write(to: URL(fileURLWithPath: dir).appendingPathComponent("composer-\(width.name)-\(state).png"))
            }
        }
    }

    /// Where the row's controls lay out, as `ComposerControlFrames` reports them.
    @MainActor private final class Frames {
        var value: [String: CGRect] = [:]
    }

    private func layOut(text: String, running: Bool, width: Width) async throws
        -> (host: NSHostingView<AnyView>, frames: [String: CGRect]) {
        let frames = Frames()
        let composer = ComposerBox(
            text: .constant(text), images: .constant([]), files: .constant([]), placeholder: "Ask anything", models: [],
            current: Self.model, mode: .ask, running: running,
            choose: { _ in }, setMode: { _ in }, send: {}, stop: {}
        ) {
            Label("trash-can-01", systemImage: "desktopcomputer")
            Spacer()
        }
        .environment(\.focusesPrompt, false)
        .environment(\.minimumHitSize, width.hit)
        .padding(.vertical, 12)
        .frame(width: width.points)
        .background(Theme.canvas)
        .environment(\.colorScheme, .dark)
        .onPreferenceChange(ComposerControlFrames.self) { value in MainActor.assumeIsolated { frames.value = value } }
        let host = NSHostingView(rootView: AnyView(composer))
        host.appearance = NSAppearance(named: .darkAqua)
        host.frame = CGRect(origin: .zero, size: CGSize(width: width.points, height: 10))
        host.frame.size = host.fittingSize
        let window = NSWindow(contentRect: host.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.contentView = host
        for _ in 0..<5 {
            host.layoutSubtreeIfNeeded()
            try await Task.sleep(for: .milliseconds(100))
        }
        return (host, frames.value)
    }
}
#endif
