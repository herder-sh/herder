import XCTest

/// Scratch probe: `$` tapped on the on-screen keyboard in a demo session.
final class ProbeSkillUITests: XCTestCase {
    @MainActor
    func testProbe() throws {
        let app = XCUIApplication()
        app.launchEnvironment["HERDER_PROFILE"] = "h4-probe-\(UUID().uuidString)"
        app.launchEnvironment["HERDER_FAKE_FLEET"] = ProcessInfo.processInfo.environment["HERDER_PAIR_LINK"]
        app.launchEnvironment["HERDER_FAKE_PASSKEY"] = ProcessInfo.processInfo.environment["HERDER_PASSKEY"]
        app.launch()
        XCTAssertTrue(app.tabBars.buttons["Sessions"].waitForExistence(timeout: 60))
        app.tabBars.buttons["Sessions"].tap()
        let row = app.buttons.matching(NSPredicate(format: "label CONTAINS %@", "Rate-limit the public API")).firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 60))
        row.tap()
        let composer = app.descendants(matching: .any)["composer"].firstMatch
        XCTAssertTrue(composer.waitForExistence(timeout: 20))
        composer.tap()
        XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 10))
        shoot("1-keyboard")
        let more = app.keyboards.keys["more"].firstMatch
        if more.exists { more.tap() } else { app.keyboards.buttons["more"].firstMatch.tap() }
        shoot("2-numbers")
        let dollar = app.keyboards.keys["$"].firstMatch
        print("PROBE dollar key exists: \(dollar.exists)")
        if dollar.exists { dollar.tap() } else { composer.typeText("$") }
        Thread.sleep(forTimeInterval: 2)
        shoot("3-dollar")
        print("PROBE composer value: \(String(describing: composer.value))")
        print("PROBE picker: \(app.descendants(matching: .any)["skill-picker"].exists) empty: \(app.descendants(matching: .any)["skill-picker-empty"].exists)")
        print("PROBE options: \(app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'skill-option-'")).count)")
        print("PROBE tree:\n\(app.debugDescription)")
        composer.typeText("rev")
        Thread.sleep(forTimeInterval: 2)
        shoot("4-rev")
        print("PROBE options after rev: \(app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'skill-option-'")).count)")
    }

    @MainActor
    private func shoot(_ name: String) {
        let shot = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        shot.name = name
        shot.lifetime = .keepAlways
        add(shot)
    }
}
