import XCTest

/// Manages a hub's secrets: against the fake hub (`fake_daemon --hub` prints its link; pass
/// it to `xcodebuild test` as `TEST_RUNNER_HERDER_HUB_LINK`), whose hosts are `devbox` and
/// `laptop`, opens its page from Hub and its Secrets tab, adds a set with New set, adds a secret
/// to it and grants the set to a host, then goes back to Hub.
final class SecretsUITests: XCTestCase {
    @MainActor
    func testAddingASetAndASecretAndGrantingIt() throws {
        let link = try XCTUnwrap(ProcessInfo.processInfo.environment["HERDER_HUB_LINK"], "needs HERDER_HUB_LINK")
        let app = XCUIApplication()
        try app.launchOnFakeFleet([link])

        app.select(tab: "Hub")
        let open = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'machines.paired.'")).firstMatch
        XCTAssertTrue(open.waitForExistence(timeout: 30), "Hub shows no hub")
        for _ in 0..<5 where !open.isHittable { app.swipeUp() }
        open.tap()
        let secrets = app.segmentedControls["hub-tabs"].buttons["Secrets"]
        XCTAssertTrue(secrets.waitForExistence(timeout: 15), "the hub's page has no Secrets tab")
        secrets.select("Secrets")

        // A set, named in the New set sheet.
        let newSet = app.buttons["secret-set-new"].firstMatch
        XCTAssertTrue(newSet.waitForExistence(timeout: 15), "the hub's page did not list its sets")
        newSet.tap()
        let name = app.textFields["secret-set-name"]
        XCTAssertTrue(name.waitForExistence(timeout: 10), "New set did not ask for a name")
        let set = "ci-\(Int.random(in: 1000...9999))"
        enter(set, into: name)
        app.buttons["secret-set-create"].tap()
        let add = app.buttons["secret-add-\(set)"]
        XCTAssertTrue(add.waitForExistence(timeout: 10), "the new set did not show")

        // A secret in it; its value goes into a secure field and never shows.
        add.tap()
        let secretName = app.textFields["secret-name"]
        XCTAssertTrue(secretName.waitForExistence(timeout: 10))
        enter("NPM_TOKEN", into: secretName)
        enter("Publishes packages to npm", into: app.textFields["secret-description"])
        let value = app.secureTextFields["secret-value"]
        XCTAssertTrue(value.exists, "the value is not typed into a secure field")
        // A secure field can drop what is typed before it has taken focus, and Save is enabled
        // either way: the sheet then says "Enter the value." under it. Type it again and save
        // until the sheet takes it.
        let save = app.buttons["secret-save"]
        let refused = app.staticTexts["Enter the value."]
        let secret = app.descendants(matching: .any)["secret-\(set)-NPM_TOKEN"].firstMatch
        for _ in 1...3 {
            value.tap()
            value.typeText("npm_s3cr3t")
            save.tap()
            if secret.waitForExistence(timeout: 10) || !refused.exists { break }
            XCTAssertFalse(app.staticTexts["secret-error"].exists, "the hub refused the secret")
        }
        XCTAssertTrue(secret.waitForExistence(timeout: 10), "the secret did not show in its set")
        XCTAssertTrue(app.staticTexts["Publishes packages to npm"].exists)
        XCTAssertFalse(app.staticTexts["npm_s3cr3t"].exists)

        // Granted to devbox: the switch stays on once the hub lists the set again.
        let grant = app.switches["secret-grant-\(set)-devbox"]
        XCTAssertTrue(grant.waitForExistence(timeout: 5))
        XCTAssertEqual(grant.value as? String, "0")
        grant.tap()
        let granted = expectation(for: NSPredicate(format: "value == '1' AND isEnabled == true"), evaluatedWith: grant)
        wait(for: [granted], timeout: 10)
        XCTAssertFalse(app.staticTexts.matching(identifier: "secrets-error").firstMatch.exists)

        // The page was pushed on Hub: Back returns there.
        app.navigationBars.buttons.element(boundBy: 0).tap()
        XCTAssertTrue(open.waitForExistence(timeout: 5), "Back did not return to Hub")
    }

    /// Types `text` into `field` until it holds exactly that: the simulator can drop keystrokes
    /// typed before a field has taken focus, and the test would then go on with another name.
    @MainActor
    private func enter(_ text: String, into field: XCUIElement) {
        for _ in 1...3 {
            field.tap()
            let typed = field.value as? String ?? ""
            if typed == text { return }
            let placeholder = field.placeholderValue ?? ""
            if !typed.isEmpty, typed != placeholder {
                field.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: typed.count))
            }
            field.typeText(text)
            if field.value as? String == text { return }
        }
        XCTAssertEqual(field.value as? String, text, "the field never took what was typed")
    }
}
