import XCTest

/// A long press on a message selects a word of it, in place, with the edit menu over it: to
/// select any part of the message, or copy all of it. Opens the session of `fake-host-1` waiting
/// on an approval, against the fake daemons of `FakeFleetUITests`, pairing first unless an
/// earlier test did.
final class TranscriptCopyUITests: XCTestCase {
    @MainActor
    func testLongPressingAMessageSelectsTextInIt() throws {
        let app = XCUIApplication()
        try app.launchOnFakeFleet()

        app.openWaitingTask()
        let message = app.message("Run the tests.")
        XCTAssertTrue(message.waitForExistence(timeout: 10))

        XCTAssertTrue(longPress(message, until: app.menuItems["Copy"]), "a long press selected nothing")
        XCTAssertTrue(app.menuItems["Copy message"].exists, "the edit menu does not copy the message")
        // The selection stays in the transcript: no menu of the whole message lifted out of it.
        XCTAssertTrue(message.isHittable)
        app.menuItems["Copy message"].tap()
        XCTAssertTrue(app.menuItems["Copy"].waitForNonExistence(timeout: 5))
    }

    /// A long press and Select All select the whole message, which Copy copies: pasted into the
    /// composer, it reads as the message does.
    @MainActor
    func testSelectingAllOfAMessageCopiesItWhole() throws {
        let app = XCUIApplication()
        try app.launchOnFakeFleet()

        app.openWaitingTask()
        let message = app.message("Run the tests.")
        XCTAssertTrue(message.waitForExistence(timeout: 10))

        let selectAll = app.menuItems["Select All"]
        XCTAssertTrue(longPress(message, until: selectAll), "the edit menu cannot select the whole message")
        selectAll.tap()
        let copy = app.menuItems["Copy"]
        XCTAssertTrue(copy.waitForExistence(timeout: 5))
        copy.tap()

        let composer = app.descendants(matching: .any)["composer"].firstMatch
        XCTAssertTrue(composer.waitForExistence(timeout: 10))
        composer.press(forDuration: 1)
        let paste = app.menuItems["Paste"]
        XCTAssertTrue(paste.waitForExistence(timeout: 5), "nothing was copied")
        paste.tap()
        XCTAssertEqual(composer.value as? String, "Run the tests.")
        // Cleared, so no draft is left for the next test.
        composer.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: "Run the tests.".count))
    }

    /// Comment, in the edit menu over a selection in what the agent wrote, opens a field for it at
    /// the selection; the comment then waits in the composer.
    @MainActor
    func testCommentingOnAPassageOfAMessage() throws {
        let app = XCUIApplication()
        try app.launchOnFakeFleet()

        app.select(tab: "Chats")
        app.navigationBars["Chats"].buttons["New chat"].tap()
        let composer = app.textViews["composer"].firstMatch
        XCTAssertTrue(composer.waitForExistence(timeout: 10))
        composer.tap()
        composer.typeText("Say hello.")
        app.buttons["Send"].tap()
        let message = app.message("Hello, world.")
        XCTAssertTrue(message.waitForExistence(timeout: 15), "the agent did not answer")

        let comment = app.menuItems["Comment"]
        XCTAssertTrue(longPress(message, until: comment), "the edit menu has no Comment")
        comment.tap()
        let field = app.descendants(matching: .any)["passage-comment-field"].firstMatch
        XCTAssertTrue(field.waitForExistence(timeout: 5), "no field to comment in")
        field.tap()
        field.typeText("Say it louder")
        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.name = "Comment on a passage"
        shot.lifetime = .keepAlways
        add(shot)
        app.buttons["add-passage-comment"].tap()
        XCTAssertTrue(field.waitForNonExistence(timeout: 5), "the field stayed open")
        XCTAssertTrue(app.staticTexts["Say it louder"].waitForExistence(timeout: 5), "the comment is not in the composer")
        // Taken out, so no draft is left for the next test.
        app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Remove comment'")).firstMatch.tap()
    }

    /// Long-presses `message` until the edit menu shows `item`: once the session has slid in
    /// from the Board, which it is still doing when the message first exists, and up to three
    /// times, as a person presses again. On a loaded CI runner the simulator can stall for
    /// seconds: the recordings of both failures (#766, #780) show the message at rest for 4 to
    /// 7 s before the press, and the session's "Working…" clock jumping 6:57 to 7:02 across the
    /// press. A press that spans a stall reaches the text view as a tap and selects nothing.
    @MainActor
    private func longPress(_ message: XCUIElement, until item: XCUIElement) -> Bool {
        var frame = message.frame
        for _ in 0..<10 {
            Thread.sleep(forTimeInterval: 0.3)
            if message.isHittable && message.frame == frame { break }
            frame = message.frame
        }
        for _ in 0..<3 {
            message.coordinate(withNormalizedOffset: CGVector(dx: 0.15, dy: 0.5)).press(forDuration: 1)
            if item.waitForExistence(timeout: 3) { return true }
        }
        return false
    }
}
