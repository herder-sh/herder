import AppKit
import XCTest

/// Throwaway: measures, in pixels, the empty space the Mac transcript shows. Never merge.
@MainActor
final class BlankReproUITests: XCTestCase {
    private static let long = "A long transcript"
    private static let coordinator = "A long coordinator"
    private var app: XCUIApplication!
    private var name_ = ""
    private var holes = 0
    private var steps = 0

    override func setUp() async throws {
        continueAfterFailure = true
        let environment = ProcessInfo.processInfo.environment
        name_ = environment["HERDER_LABEL"] ?? "?"
        let path = try XCTUnwrap(environment["HERDER_APP"])
        app = XCUIApplication(url: URL(fileURLWithPath: path))
        app.launchEnvironment["HERDER_PROFILE"] = "ui-tests-\(UUID().uuidString)"
        app.launchEnvironment["HERDER_FAKE_FLEET"] = try XCTUnwrap(environment["HERDER_PAIR_LINK"])
        app.launchEnvironment["HERDER_FAKE_PASSKEY"] = try XCTUnwrap(environment["HERDER_PASSKEY"])
        app.launch()
    }

    override func tearDown() async throws {
        say("SUMMARY holes=\(holes) steps=\(steps)")
        app?.terminate()
        // A test that passes keeps no recording.
        if ProcessInfo.processInfo.environment["HERDER_KEEP"] == "1" { XCTFail("keeps the recording") }
    }

    /// The composer growing a line at a time at the transcript's end, then emptied.
    func testComposer() throws {
        zoom()
        try open(Self.long)
        for i in 1...3 { send("delivered \(i)"); Thread.sleep(forTimeInterval: 1) }
        for i in 1...2 { send("Next step."); turnEnds(); check("turn \(i)") }
        for round in 1...3 {
            composer.click()
            for line in 1...11 {
                composer.typeText("line \(line)")
                app.typeKey(.return, modifierFlags: .shift)
                check("round \(round) line \(line)", walk: true)
            }
            app.typeKey("a", modifierFlags: .command)
            app.typeKey(.delete, modifierFlags: [])
            check("round \(round) emptied", walk: true)
        }
        composer.click()
        for part in 1...8 {
            composer.typeText("Cap the retries and persist before acking, then tell the caller which of them it was. ")
            check("wrapped \(part)", walk: true)
        }
    }

    /// Up and down two long sessions, by small and large scrolls, and switching between them.
    func testScrollAndSwitch() throws {
        zoom()
        for session in [Self.long, Self.coordinator, Self.long, Self.coordinator] {
            try open(session)
            check("\(session) opened")
            for (i, by) in ([40, 120, 400, 900, 2500, 300, 5000, 60, 1500, 700] as [CGFloat]).enumerated() {
                transcript.scroll(byDeltaX: 0, deltaY: by)
                check("\(session) up \(i) by \(Int(by))")
            }
            for (i, by) in ([500, 90, 2000, 700, 4000, 20000] as [CGFloat]).enumerated() {
                transcript.scroll(byDeltaX: 0, deltaY: -by)
                check("\(session) down \(i) by \(Int(by))")
            }
        }
    }

    /// The window's height and width dragged, at the end and up the transcript.
    func testResize() throws {
        zoom()
        try open(Self.long)
        for place in ["end", "up"] {
            if place == "up" { transcript.scroll(byDeltaX: 0, deltaY: 1500) }
            for (i, by) in ([-60, -90, 40, -50, 110, 50] as [CGFloat]).enumerated() {
                drag(x: 0.5, y: 1, dx: 0, dy: by)
                check("\(place) height \(i) by \(Int(by))")
            }
            for (i, by) in ([-90, -60, 80, 70] as [CGFloat]).enumerated() {
                drag(x: 1, y: 0.5, dx: by, dy: 0)
                check("\(place) width \(i) by \(Int(by))")
            }
        }
    }

    /// Turns streaming in at the end, and folded work opened, read and folded.
    func testStreamAndFolds() throws {
        zoom()
        try open(Self.long)
        for i in 1...2 {
            send("Next step, slowly.")
            for s in 1...8 { check("stream \(i) at \(s)") }
            turnEnds()
            check("stream \(i) folded")
        }
        for i in 1...4 {
            let work = app.buttons.matching(identifier: "turn-work").allElementsBoundByIndex.last { $0.isHittable }
            guard let work else { say("no fold in view"); break }
            work.click()
            check("fold \(i) opened")
            for by in [400, -700, 1100] as [CGFloat] {
                transcript.scroll(byDeltaX: 0, deltaY: by)
                check("fold \(i) scrolled \(Int(by))")
            }
        }
    }

    // MARK: Measuring

    private struct Look: @unchecked Sendable { var gap: CGFloat; var top: CGFloat; var height: CGFloat; var ink: Int; var shot: XCUIScreenshot }

    /// The tallest band of the transcript's view with nothing drawn in it, in points.
    private func look() -> Look? {
        let window = app.windows.firstMatch
        let (outer, inner) = (window.frame, transcript.frame)
        let shot = window.screenshot()
        guard let image = shot.image.cgImage(forProposedRect: nil, context: nil, hints: nil), outer.width > 0 else { return nil }
        let scale = CGFloat(image.width) / outer.width
        // Without the rail on the left and the scroller on the right.
        let rect = CGRect(x: (inner.minX - outer.minX + 60) * scale, y: (inner.minY - outer.minY + 2) * scale,
                          width: (inner.width - 90) * scale, height: (inner.height - 4) * scale).integral
        guard let part = image.cropping(to: rect) else { return nil }
        let (w, h) = (part.width, part.height)
        guard w > 0, h > 0,
              let context = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
                                      space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue),
              let data = context.data else { return nil }
        context.draw(part, in: CGRect(x: 0, y: 0, width: w, height: h))
        let pixels = data.bindMemory(to: UInt8.self, capacity: w * h * 4)
        var (best, bestTop, run, ink) = (0, 0, 0, 0)
        for y in 0..<h {
            var (low, high) = (765, 0)
            for x in 0..<w {
                let i = (y * w + x) * 4
                let light = Int(pixels[i]) + Int(pixels[i + 1]) + Int(pixels[i + 2])
                low = min(low, light); high = max(high, light)
            }
            if high - low > 60 { ink += 1; run = 0 } else {
                run += 1
                if run > best { best = run; bestTop = y - run + 1 }
            }
        }
        return Look(gap: CGFloat(best) / scale, top: CGFloat(bestTop) / scale, height: CGFloat(h) / scale,
                    ink: ink, shot: shot)
    }

    private nonisolated static func empty(_ look: Look) -> Bool { look.gap > max(110, look.height * 0.35) }

    /// Half a second after `step`: whether the transcript shows a hole; if so, whether it is
    /// still there three seconds on, and with `walk` how far up the reader has to scroll.
    private func check(_ step: String, walk: Bool = false) {
        steps += 1
        Thread.sleep(forTimeInterval: 0.5)
        guard let first = look() else { return say("\(step): no picture") }
        let size = "gap=\(Int(first.gap)) at=\(Int(first.top)) of=\(Int(first.height)) ink=\(first.ink)"
        guard Self.empty(first) else { return say("ok \(step) \(size)") }
        Thread.sleep(forTimeInterval: 3)
        let later = look()
        let stays = later.map { Self.empty($0) } ?? false
        say("HOLE \(step) \(size) after3s=\(later.map { Int($0.gap) } ?? -1) \(stays ? "STAYS" : "gone")")
        guard stays, let later else { return }
        holes += 1
        attach(later.shot, "\(name_) \(step) hole")
        XCTFail("\(step): \(Int(later.gap)) of \(Int(later.height)) points empty")
        guard walk else { return }
        for i in 1...30 {
            transcript.scroll(byDeltaX: 0, deltaY: 40)
            Thread.sleep(forTimeInterval: 0.3)
            guard let now = look() else { continue }
            say("  WALK \(step) scrolls=\(i) gap=\(Int(now.gap)) ink=\(now.ink)")
            if !Self.empty(now) { attach(now.shot, "\(name_) \(step) back after \(i) scrolls"); break }
        }
        transcript.scroll(byDeltaX: 0, deltaY: -20000)
        Thread.sleep(forTimeInterval: 0.5)
        composer.click()
        app.typeKey(.downArrow, modifierFlags: .command)
    }

    private func say(_ line: String) {
        print("REPRO \(name_) \(name) \(line)")
        fflush(stdout)
    }

    private func attach(_ shot: XCUIScreenshot, _ title: String) {
        let attachment = XCTAttachment(screenshot: shot)
        attachment.name = title
        attachment.lifetime = .keepAlways
        add(attachment)
    }

    // MARK: Driving, as LongTranscriptUITests

    private var transcript: XCUIElement { app.descendants(matching: .any)["transcript"].firstMatch }
    private var composer: XCUIElement { app.descendants(matching: .any)["composer"].firstMatch }

    private func turnEnds() {
        let stop = app.buttons["Interrupt"].firstMatch
        _ = stop.waitForExistence(timeout: 3)
        _ = stop.waitForNonExistence(timeout: 40)
    }

    private func send(_ text: String) {
        composer.click()
        composer.typeText(text)
        app.typeKey(.return, modifierFlags: [])
    }

    private func drag(x: CGFloat, y: CGFloat, dx: CGFloat, dy: CGFloat) {
        let window = app.windows.firstMatch
        let before = window.frame.size
        for inset in [0, -2, 2] as [CGFloat] where window.frame.size == before {
            let point = window.coordinate(withNormalizedOffset: CGVector(dx: x, dy: y))
                .withOffset(CGVector(dx: x == 1 ? inset : 0, dy: y == 1 ? inset : 0))
            point.press(forDuration: 0.2, thenDragTo: point.withOffset(CGVector(dx: dx, dy: dy)))
        }
        say("window \(before) -> \(window.frame.size)")
    }

    private func zoom() {
        let window = app.windows.firstMatch
        XCTAssertTrue(window.waitForExistence(timeout: 30))
        app.menuBars.menuBarItems["Window"].click()
        let zoom = app.menuBars.menuItems["Zoom"]
        if zoom.waitForExistence(timeout: 2) { zoom.click() } else { app.typeKey(.escape, modifierFlags: []) }
        Thread.sleep(forTimeInterval: 1)
        let screen = app.menuBars.firstMatch.frame
        if !screen.isEmpty, window.frame.minX < screen.minX || window.frame.maxX > screen.maxX {
            app.typeKey("f", modifierFlags: [.function, .control])
            Thread.sleep(forTimeInterval: 1)
        }
    }

    private func open(_ session: String) throws {
        let row = app.buttons.matching(NSPredicate(format: "label CONTAINS %@", ", \(session),")).firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 30), "\(session) is not listed")
        let titles = app.staticTexts.matching(NSPredicate(format: "label == %@", session))
        let listed = titles.count
        for _ in 0..<3 where titles.count <= listed {
            Thread.sleep(forTimeInterval: 1)
            row.click()
            _ = transcript.waitForExistence(timeout: 5)
            for _ in 0..<20 where titles.count <= listed { Thread.sleep(forTimeInterval: 0.25) }
        }
        if titles.count <= listed { say("not sure \(session) opened") }
        try XCTSkipUnless(composer.waitForExistence(timeout: 15), "\(session) did not open")
        Thread.sleep(forTimeInterval: 1)
    }
}
