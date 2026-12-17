import XCTest

/// Mentions a skill in the composer with `$`: against the fake daemons of `FakeFleetUITests`, the
/// session of `fake-host-1` waiting on an approval has the project skill its repository checks
/// in, `deploy`. The prompt queues behind the approval, so the queue shows the text sent.
final class SkillMentionUITests: XCTestCase {
    @MainActor
    func testDollarOpensThePickerAndTheChosenSkillIsSentAsItsName() throws {
        let app = XCUIApplication()
        try app.launchOnFakeFleet()

        app.openWaitingTask()
        let composer = app.descendants(matching: .any)["composer"].firstMatch
        XCTAssertTrue(composer.waitForExistence(timeout: 10))
        composer.tap()
        XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5))

        // `$` opens the picker of the session's skills.
        composer.typeText("$")
        let option = app.buttons["skill-option-deploy"]
        XCTAssertTrue(option.waitForExistence(timeout: 10), "typing $ opened no skill picker")
        // Typing narrows it; choosing completes the mention and closes it.
        composer.typeText("dep")
        XCTAssertTrue(option.waitForExistence(timeout: 2))
        option.tap()
        XCTAssertTrue(option.waitForNonExistence(timeout: 5), "the picker stayed open")

        // The chip, with the skill's description.
        let chip = app.descendants(matching: .any)["skill-chip-deploy"].firstMatch
        XCTAssertTrue(chip.waitForExistence(timeout: 5))
        XCTAssertTrue(chip.staticTexts["Deploy the app to staging."].exists)

        composer.typeText("to staging.")
        app.buttons["Send"].tap()
        // What was sent: the mention as `$name`, queued behind the approval.
        XCTAssertTrue(app.staticTexts["$deploy to staging."].waitForExistence(timeout: 10))
        XCTAssertFalse(chip.exists)
    }

    /// A `$` typed before what the prompt says already, where a tap put the caret (or where it
    /// is when a kept draft comes back): only one typed at the end opened the picker.
    @MainActor
    func testDollarBeforeTheTextOpensThePickerAtTheCaret() throws {
        let app = XCUIApplication()
        try app.launchOnFakeFleet()

        app.openWaitingTask()
        let composer = app.descendants(matching: .any)["composer"].firstMatch
        XCTAssertTrue(composer.waitForExistence(timeout: 10))
        composer.tap()
        XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 15), "tapping the prompt shows no keyboard")
        composer.typeText("to staging.")
        // The caret to the start, as a tap there puts it.
        composer.coordinate(withNormalizedOffset: CGVector(dx: 0, dy: 0.5)).tap()

        composer.typeText("$dep")
        let option = app.buttons["skill-option-deploy"]
        XCTAssertTrue(option.waitForExistence(timeout: 10), "typing $dep before the text opened no skill picker")
        option.tap()
        XCTAssertTrue(option.waitForNonExistence(timeout: 5), "the picker stayed open")
        XCTAssertEqual(composer.value as? String, "$deploy to staging.")

        app.buttons["Send"].tap()
        XCTAssertTrue(app.staticTexts["$deploy to staging."].waitForExistence(timeout: 10))
    }

    /// Tab, on a hardware keyboard, accepts the picker's first skill as Return does.
    @MainActor
    func testTabChoosesTheFirstSkill() throws {
        let app = XCUIApplication()
        try app.launchOnFakeFleet()

        app.openWaitingTask()
        let composer = app.descendants(matching: .any)["composer"].firstMatch
        XCTAssertTrue(composer.waitForExistence(timeout: 10))
        composer.tap()

        composer.typeText("$dep")
        let option = app.buttons["skill-option-deploy"]
        XCTAssertTrue(option.waitForExistence(timeout: 10), "typing $dep opened no skill picker")
        composer.typeText("\t")
        XCTAssertTrue(option.waitForNonExistence(timeout: 5), "Tab left the picker open")
        XCTAssertTrue(app.descendants(matching: .any)["skill-chip-deploy"].firstMatch.waitForExistence(timeout: 5))
        XCTAssertEqual(composer.value as? String, "$deploy ")

        // Sent, so no draft is left for the next test.
        composer.typeText("now.")
        app.buttons["Send"].tap()
        XCTAssertTrue(app.staticTexts["$deploy now."].waitForExistence(timeout: 10))
    }
}
