import AppKit
import XCTest

/// A local audit tour (not for CI): opens each Mac screen on the demo fleet and writes a wide and
/// a narrow window screenshot of it, with a list of its unlabelled controls, to `AUDIT_OUT`.
@MainActor
final class AuditUITests: XCTestCase {
    private var app: XCUIApplication!
    private var out: URL!
    private var log = ""

    override func setUp() async throws {
        continueAfterFailure = true
        let environment = ProcessInfo.processInfo.environment
        out = URL(fileURLWithPath: environment["AUDIT_OUT"] ?? "/tmp/mac-audit")
        try? FileManager.default.createDirectory(at: out, withIntermediateDirectories: true)
        let path = try XCTUnwrap(environment["HERDER_APP"], "needs HERDER_APP")
        app = XCUIApplication(url: URL(fileURLWithPath: path))
        app.launchEnvironment["HERDER_PROFILE"] = "audit-\(UUID().uuidString)"
        app.launchEnvironment["HERDER_FAKE_FLEET"] = try XCTUnwrap(environment["HERDER_PAIR_LINK"])
        app.launchEnvironment["HERDER_FAKE_PASSKEY"] = try XCTUnwrap(environment["HERDER_PASSKEY"])
        app.launch()
    }

    override func tearDown() async throws {
        try? log.write(to: out.appendingPathComponent("log.txt"), atomically: true, encoding: .utf8)
        app?.terminate()
    }

    func testTour() throws {
        resize(CGSize(width: 1440, height: 900))
        XCTAssertTrue(app.buttons.matching(NSPredicate(format: "label CONTAINS 'Upgrade date-fns'")).firstMatch
            .waitForExistence(timeout: 60))
        settle()
        let tour = (ProcessInfo.processInfo.environment["AUDIT_TOUR"] ?? "all").split(separator: ",").map(String.init)
        let all = tour == ["all"]
        func on(_ name: String) -> Bool { all || tour.contains(name) }

        if on("sections") {
            for name in ["Sessions", "Machines", "Providers", "Hub", "Integrations", "Bots", "Chats", "Skills", "api"] {
                if section(name) { both("section-\(name)") }
            }
        }
        if on("sessions") {
            for title in ["Audit webhook retries", "Upgrade date-fns to v4", "Run checkout e2e in more browsers",
                          "Move invoices onto the ledger", "Fix the flaky checkout e2e test", "Roll out 30-day log retention"] {
                if open(title) { both("session-\(slug(title))") }
            }
        }
        if on("chrome") {
            _ = open("Roll out 30-day log retention")
            app.typeKey("f", modifierFlags: .command); settle(); shoot("find")
            app.typeKey(.escape, modifierFlags: []); settle()
            menuBar()
            app.typeKey("n", modifierFlags: .command); settle(); shoot("cmd-n"); closeAny()
            app.typeKey(",", modifierFlags: .command); settle(); shootScreen("settings")
            app.typeKey("w", modifierFlags: .command); settle()
            app.typeKey("/", modifierFlags: .command); settle(); shoot("cmd-slash"); closeAny()
        }
        if on("buttons") {
            // Every header button of each section, pressed one at a time.
            for name in ["Sessions", "Machines", "Providers", "Hub", "Integrations", "Skills"] {
                guard section(name) else { continue }
                let buttons = app.windows.firstMatch.buttons.allElementsBoundByIndex
                    .filter { $0.frame.minY < 120 && $0.isHittable }
                    .map { ($0.label, $0.identifier) }
                for (label, id) in buttons where !["Back", "Forward"].contains(label) && !label.isEmpty {
                    guard section(name) else { break }
                    let button = id.isEmpty ? app.buttons[label].firstMatch : app.buttons[id].firstMatch
                    guard button.exists, button.isHittable else { continue }
                    button.click(); settle()
                    shootScreen("btn-\(name)-\(slug(label.isEmpty ? id : label))")
                    closeAny()
                }
            }
        }
        if on("hubpages") {
            for machine in ["devbox", "studio", "laptop"] {
                guard section("Hub") else { break }
                let row = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", machine)).firstMatch
                if row.waitForExistence(timeout: 5) { row.click(); settle(); both("machine-\(machine)") }
            }
        }
    }

    // MARK: Helpers

    private func slug(_ s: String) -> String {
        String(s.lowercased().map { $0.isLetter || $0.isNumber ? $0 : "-" }.prefix(40))
    }

    private func menuBar() {
        var text = ""
        for bar in app.menuBars.menuBarItems.allElementsBoundByIndex {
            text += "## \(bar.title)\n"
            bar.click()
            for item in bar.menuItems.allElementsBoundByIndex {
                let key = item.value(forKey: "keyboardShortcut") ?? ""
                text += "- \(item.title) enabled=\(item.isEnabled) \(key)\n"
            }
            app.typeKey(.escape, modifierFlags: [])
        }
        try? text.write(to: out.appendingPathComponent("menubar.txt"), atomically: true, encoding: .utf8)
    }

    private func closeAny() {
        for _ in 0..<3 {
            if app.sheets.firstMatch.exists || app.popovers.firstMatch.exists || app.menus.firstMatch.exists {
                app.typeKey(.escape, modifierFlags: [])
                settle()
            }
        }
        if app.sheets.firstMatch.exists {
            let close = app.sheets.firstMatch.buttons.matching(NSPredicate(format: "label IN {'Close','Cancel','Done'}")).firstMatch
            if close.exists { close.click(); settle() }
        }
        if app.windows.count > 1, app.windows.firstMatch.title == "Settings" {
            app.typeKey("w", modifierFlags: .command)
        }
    }

    private func both(_ name: String) {
        shoot("\(name)-wide")
        resize(CGSize(width: 900, height: 700))
        settle()
        shoot("\(name)-narrow")
        resize(CGSize(width: 1440, height: 900))
        settle()
    }

    private func shoot(_ name: String) {
        let data = app.windows.firstMatch.screenshot().pngRepresentation
        try? data.write(to: out.appendingPathComponent("\(name).png"))
        unlabelled(name)
    }

    private func shootScreen(_ name: String) {
        try? XCUIScreen.main.screenshot().pngRepresentation.write(to: out.appendingPathComponent("\(name).png"))
        unlabelled(name)
    }

    /// Controls whose label is empty or an SF Symbol's name.
    private func unlabelled(_ name: String) {
        var lines: [String] = []
        for type in [XCUIElement.ElementType.button, .menuButton, .popUpButton, .checkBox, .textField] {
            for e in app.descendants(matching: type).allElementsBoundByIndex where e.exists {
                let label = e.label
                if label.isEmpty || label.range(of: #"^[a-z0-9]+(\.[a-z0-9]+)+$"#, options: .regularExpression) != nil {
                    lines.append("  \(type.rawValue) '\(label)' id=\(e.identifier) help=\(e.title) frame=\(e.frame)")
                }
            }
        }
        log += "\(name)\n" + lines.joined(separator: "\n") + "\n"
    }

    private func open(_ title: String) -> Bool {
        _ = section("Sessions")
        let row = app.buttons.matching(NSPredicate(format: "label CONTAINS %@", ", \(title),")).firstMatch
        guard row.waitForExistence(timeout: 10) else { log += "missing \(title)\n"; return false }
        for step in 0..<10 where !app.windows.firstMatch.frame.contains(row.frame) {
            app.scrollViews.firstMatch.scroll(byDeltaX: 0, deltaY: step < 4 ? -250 : 250)
        }
        row.click()
        settle()
        return true
    }

    private func section(_ name: String) -> Bool {
        let row = app.buttons.matching(NSPredicate(format: "label == %@ OR label BEGINSWITH %@", name, "\(name), ")).firstMatch
        guard row.waitForExistence(timeout: 10) else { log += "missing section \(name)\n"; return false }
        row.click()
        settle()
        return true
    }

    private func settle() { Thread.sleep(forTimeInterval: 1.5) }

    private func resize(_ size: CGSize) {
        let window = app.windows.firstMatch
        guard window.waitForExistence(timeout: 10) else { return }
        let bar = window.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0)).withOffset(CGVector(dx: 0, dy: 10))
        bar.press(forDuration: 0.2, thenDragTo: bar.withOffset(CGVector(dx: -window.frame.minX, dy: 40 - window.frame.minY)))
        let frame = window.frame
        let corner = window.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: frame.width - 2, dy: frame.height - 2))
        corner.press(forDuration: 0.2, thenDragTo: window.coordinate(withNormalizedOffset: .zero)
            .withOffset(CGVector(dx: size.width - 2, dy: size.height - 2)))
    }
}
