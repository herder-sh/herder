import XCTest

extension XCUIApplication {
    /// A transcript message's text, a text view to select in, found by what it says.
    func message(_ text: String) -> XCUIElement {
        textViews.matching(NSPredicate(format: "value == %@", text)).firstMatch
    }

    /// Opens the task waiting on you from its Board row: `fake-host-1`'s session with an approval.
    @MainActor
    func openWaitingTask() {
        let task = buttons.matching(NSPredicate(format: "label BEGINSWITH 'Waiting for you, '")).firstMatch
        XCTAssertTrue(task.waitForExistence(timeout: 15))
        task.tap()
    }

    /// The links of the fake daemons the tests run against (`fake_daemon --share` prints the
    /// first; pass it to `xcodebuild test` as `TEST_RUNNER_HERDER_PAIR_LINK`), and `extra` ones.
    /// The app signs in to them with the passkey the fake daemons print, which every one of them
    /// knows: pass it as `TEST_RUNNER_HERDER_PASSKEY`.
    static func fakeFleet(_ extra: [String] = []) throws -> String {
        let link = try XCTUnwrap(ProcessInfo.processInfo.environment["HERDER_PAIR_LINK"], "needs HERDER_PAIR_LINK")
        return ([link] + extra).joined(separator: " ")
    }

    /// The fake daemons' owner's passkey (`TEST_RUNNER_HERDER_PASSKEY`).
    static func fakePasskey() throws -> String {
        try XCTUnwrap(ProcessInfo.processInfo.environment["HERDER_PASSKEY"], "needs HERDER_PASSKEY")
    }

    /// Launches the app on the fake daemons, which it joins at launch unless an earlier test
    /// did (`Fleet.joinFakeFleet`), and waits for the Board.
    @MainActor
    func launchOnFakeFleet(_ extra: [String] = []) throws {
        launchEnvironment["HERDER_FAKE_FLEET"] = try Self.fakeFleet(extra)
        launchEnvironment["HERDER_FAKE_PASSKEY"] = try Self.fakePasskey()
        launch()
        XCTAssertTrue(tabBars.buttons["Sessions"].waitForExistence(timeout: 30), "the app did not show the Board")
    }

    /// Opens a tab of the tab bar.
    @MainActor
    func select(tab name: String, file: StaticString = #filePath, line: UInt = #line) {
        tabBars.buttons[name].select(name, file: file, line: line)
    }
}

extension XCUIElement {
    /// Taps a tab, of the tab bar or of a page, and checks that it is the one selected. A busy
    /// simulator can drop a tap partway, which leaves the tab before it selected: then once more.
    @MainActor
    func select(_ name: String, file: StaticString = #filePath, line: UInt = #line) {
        tap()
        if wait(for: \.isSelected, toEqual: true, timeout: 5) { return }
        tap()
        XCTAssertTrue(wait(for: \.isSelected, toEqual: true, timeout: 5), "the \(name) tab did not open",
                      file: file, line: line)
    }
}
