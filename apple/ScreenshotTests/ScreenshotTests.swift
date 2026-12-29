import XCTest
#if os(iOS)
import UIKit
#endif

/// Takes the screenshots on herder.sh: launches the app on the demo fleet whose link is in
/// `HERDER_PAIR_LINK`, with the demo user's passkey in `HERDER_PASSKEY` (`fake_daemon --demo`
/// prints both; pass them to `xcodebuild test` as `TEST_RUNNER_HERDER_PAIR_LINK` and
/// `TEST_RUNNER_HERDER_PASSKEY`), which the app signs in to at launch, then opens each screen
/// and attaches a screenshot of it, named
/// after the image it becomes. The `screenshots` workflow exports them from the result bundle.
///
/// A screen that cannot be reached is skipped with the view tree attached, so one run shows
/// every screen that works and why the others did not; the test then fails.
///
/// The iPhone's walk is two tests, each run on a demo fleet and a simulator of its own: together
/// they take longer than one CI step may. On an iPad, which shows the sidebar as the Mac does, it
/// takes only the App Store listing's screens (apple/listing/listing.toml), named `ipad-` where
/// the iPhone's are `ios-`.
@MainActor
final class ScreenshotTests: XCTestCase {
    private let app = XCUIApplication()
    private var missed: [String] = []

    #if os(macOS)
    func testMac() throws {
        guard try launch() else { return finish() }
        sessions()
        pages()
        archiving()
        project()
        finish()
    }
    #else
    /// The Board, the sessions on it, and a project's.
    func testPhoneSessions() throws {
        try XCTSkipIf(pad, "for the iPhone")
        guard try launch() else { return finish() }
        sessions()
        archiving()
        project()
        // Last: the terminal hides the composer section() goes back by.
        terminal()
        finish()
    }

    /// Hub and what it leads to, Chats and Integrations.
    func testPhonePages() throws {
        try XCTSkipIf(pad, "for the iPhone")
        guard try launch() else { return finish() }
        pages()
        finish()
    }

    func testPad() throws {
        try XCTSkipUnless(pad, "for the iPad")
        guard try launch() else { return finish() }
        padScreenshots()
        finish()
    }
    #endif

    /// Launches the app on the demo fleet; whether its Board came up.
    private func launch() throws -> Bool {
        let link = try XCTUnwrap(
            ProcessInfo.processInfo.environment["HERDER_PAIR_LINK"], "needs HERDER_PAIR_LINK")
        let passkey = try XCTUnwrap(
            ProcessInfo.processInfo.environment["HERDER_PASSKEY"], "needs HERDER_PASSKEY")
        // A profile of its own, so a run on a developer's Mac keeps off their pairings.
        app.launchEnvironment["HERDER_PROFILE"] = "screenshots"
        app.launchEnvironment["HERDER_FAKE_FLEET"] = link
        app.launchEnvironment["HERDER_FAKE_PASSKEY"] = passkey
        app.launch()
        #if os(macOS)
        resize(to: CGSize(width: 1440, height: 900))
        #endif
        #if os(macOS)
        let expand = app.buttons["Expand the sidebar"].firstMatch
        if app.windows.firstMatch.frame.width >= 1300, expand.waitForExistence(timeout: 5) { expand.click() }
        #endif

        // The Board: every open task by day, the one waiting on you an amber dot.
        guard wait(row("Upgrade date-fns to v4"), "board") else { return false }
        settle()
        return true
    }

    /// The Board, then sessions opened from it.
    private func sessions() {
        shoot(platform("home"))
        agentChat()

        // A session whose Claude subagents work in parallel, then one of them.
        if open("Audit webhook retries") {
            #if os(iOS)
            shoot("ios-session")
            #endif
            // A running turn folds its tool calls, the agents among them, under Working; unfold it
            // unless the agent's row already shows.
            let agent = app.buttons.matching(
                NSPredicate(format: "label BEGINSWITH 'Open sub-agent: Review retry backoff'")).firstMatch
            if !agent.waitForExistence(timeout: 3) {
                let work = app.buttons["turn-work"].firstMatch
                if wait(work, "working") { press(work) }
            }
            if wait(agent, "subagent row") {
                press(agent)
                settle()
                #if os(macOS)
                shoot("mac-subagents")
                #endif
                back()
            }
        }

        // The approval, pinned above the composer.
        if open("Upgrade date-fns to v4") {
            #if os(macOS)
            shoot("mac-approval")
            #else
            shoot("ios-approval")
            #endif
        }

        // A question several of whose choices may be picked, with two of them ticked.
        if open("Run checkout e2e in more browsers") {
            for label in ["Firefox", "Mobile Chrome"] {
                let choice = app.buttons.matching(NSPredicate(format: "label CONTAINS %@", label)).firstMatch
                if wait(choice, "\(label) choice") { press(choice) }
            }
            settle()
            shoot(platform("multi-select"))
        }

        #if os(macOS)
        // Failover after a limit, a handoff to another machine, a task with its children.
        if open("Move invoices onto the ledger") { shoot("mac-failover") }
        if open("Fix the flaky checkout e2e test") { shoot("mac-handoff") }
        if open("Roll out 30-day log retention") {
            shoot("mac-tasks")
            // The session header at the window's full width, the list hidden with ⌘\.
            app.typeKey("\\", modifierFlags: .command)
            settle()
            shoot("mac-session-wide")
            app.typeKey("\\", modifierFlags: .command)
            settle()
        }
        #endif
        artifact()
        agents()

        // The header's PR chip opens the task's PRs: a popover on the Mac, a sheet on the iPhone.
        // Then a child session: its banner back to the parent over the header.
        if open("Roll out 30-day log retention") {
            let chip = app.buttons["pr-chip"].firstMatch
            if wait(chip, "PR chip") {
                press(chip)
                if wait(app.buttons.matching(NSPredicate(
                    format: "label BEGINSWITH 'Pull request 214'")).firstMatch, "a PR in the PR list") {
                    settle()
                    shoot(platform("pr-list"), screen: true)
                }
                #if os(macOS)
                app.typeKey(.escape, modifierFlags: [])
                settle()
                #else
                dismiss()
                #endif
            }
            let child = app.buttons.matching(NSPredicate(
                format: "label BEGINSWITH 'Open child session: Terraform'")).firstMatch
            if wait(child, "child session") {
                reveal(child)
                press(child)
                settle()
                shoot(platform("child-session"))
            }
        }
    }

    /// The personal agent's chat over the Board, from its line at the foot, then the line once
    /// the chat has shown its answer.
    private func agentChat() {
        let line = app.descendants(matching: .any)["agent-line"].firstMatch
        guard wait(line, "the agent's line") else { return }
        press(line)
        let chat = app.descendants(matching: .any)["agent-chat"].firstMatch
        guard wait(chat, "the agent's chat") else { return }
        settle()
        shoot(platform("agent-chat"))
        let close = chat.buttons["Close"].firstMatch
        if wait(close, "the agent's chat's Close") { press(close) }
        settle()
        shoot(platform("agent-line"))
    }

    /// Every section but the Board and the projects.
    private func pages() {
        // Hub's Machines: the hub with its machines under it; then Overview's people and Add.
        if hubSection("Machines") {
            settle()
            #if os(macOS)
            shoot("mac-machines")
            // A narrower window, where the table must still fit without gaps.
            resize(to: CGSize(width: 1000, height: 900))
            settle()
            shoot("mac-machines-narrow")
            resize(to: CGSize(width: 1440, height: 900))
            settle()
            #else
            shoot("ios-machines")
            #endif
            _ = hubSection("Overview")
            // A teammate's sheet: their role on all your machines or on each, and their devices.
            // A teammate's row holds their role menu, so the Mac reads it as a menu button.
            let teammate = app.descendants(matching: .any).matching(NSPredicate(
                format: "identifier BEGINSWITH 'person-' AND label BEGINSWITH 'kim, '")).firstMatch
            if wait(teammate, "Kim in People") {
                reveal(teammate)
                press(teammate, opening: app.buttons["Done"].firstMatch)
                settle()
                shoot(platform("person-sheet"))
                let done = app.buttons["Done"].firstMatch
                if wait(done, "the person sheet's Done") { press(done) }
                settle()
            }
            // Hub's one Add asks which: a device of yours, or a machine. A device of yours waits
            // for the new device, with the code another device of yours scans under it.
            let add = app.descendants(matching: .any)["add"].firstMatch
            if wait(add, "Hub's Add") {
                press(add)
                let device = app.descendants(matching: .any).matching(NSPredicate(
                    format: "identifier == 'add-device' OR label BEGINSWITH 'A device of yours'")).firstMatch
                if wait(device, "Add's A device of yours") {
                    // A menu is a window of its own on the Mac: the screen holds both.
                    shoot(platform("add-menu"), screen: true)
                    press(device)
                    settle()
                    shoot(platform("add-device"))
                    let done = app.buttons["Done"].firstMatch
                    if wait(done, "A device of yours' Done") { press(done) }
                }
            }
        }
        #if os(macOS)
        // Chats, a list pane on the layout grid as the Board is.
        if section("Chats") { shoot("mac-chats") }
        #endif
        bots()
        skills()
        providers()
        integrations()
    }

    #if os(iOS)
    /// Whether this is an iPad, whose regular width shows the sidebar rather than the tab bar.
    private var pad: Bool { UIDevice.current.userInterfaceIdiom == .pad }

    /// The App Store listing's screens on the iPad: the Board, an approval, a task's agents,
    /// Hub, Providers, a bot conversation and a session's terminal.
    private func padScreenshots() {
        shoot("ipad-home")
        agentChat()
        if open("Upgrade date-fns to v4") { shoot("ipad-approval") }
        agents()
        if hubSection("Machines") { shoot("ipad-machines") }
        if hubSection("Providers") { shoot("ipad-providers") }
        if section("Bots") {
            let row = row("Why invoice exports time out")
            if wait(row, "a bot conversation") {
                press(row)
                settle()
                // The idle conversation's composer takes the focus; its keyboard would cover it.
                let hide = app.keyboards.buttons["Hide keyboard"].firstMatch
                if hide.exists { hide.tap() }
                settle()
                if app.keyboards.firstMatch.exists {
                    let tree = XCTAttachment(string: app.keyboards.firstMatch.debugDescription)
                    tree.name = "keyboard still up"
                    tree.lifetime = .keepAlways
                    add(tree)
                }
                shoot("ipad-bots")
            }
        }
        // The wide session header's Terminal button, as on the Mac.
        if open("Roll out 30-day log retention") {
            let button = app.buttons["Terminal"].firstMatch
            if wait(button, "the header's Terminal") {
                press(button)
                let terminal = app.descendants(matching: .any)["session-terminal"].firstMatch
                if wait(terminal, "session terminal") {
                    press(terminal)
                    settle()
                    app.typeText("PS1='devbox:log-retention $ '; clear\n")
                    app.typeText("git status && git log --oneline --decorate -3\n")
                    settle()
                    shoot("ipad-terminal")
                }
            }
        }
    }
    #endif

    /// The conversations people started from Slack through the bots, a section a bot, beside one
    /// of them on the Mac: on the iPhone, Chats' Bots switch.
    private func bots() {
        #if os(macOS)
        guard section("Bots") else { return }
        shoot("mac-bots")
        let row = row("Why invoice exports time out")
        guard wait(row, "a bot conversation") else { return }
        press(row)
        settle()
        shoot("mac-bots-session")
        #else
        guard section("Chats") else { return }
        let bots = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Bots'")).firstMatch
        guard wait(bots, "Chats' Bots switch") else { return }
        press(bots)
        guard wait(row("Why invoice exports time out"), "a bot conversation") else { return }
        settle()
        shoot("ios-bots")
        #endif
    }

    /// The wide mockup the ledger session published during its turn: its card in the thread,
    /// then the viewer at Fit width with its toolbar, then at actual size.
    private func artifact() {
        guard open("Move invoices onto the ledger") else { return }
        let card = app.buttons["artifact-open"].firstMatch
        guard wait(card, "artifact card") else { return }
        // Published during the turn, the card sits above the reply the transcript opens on.
        for _ in 0..<8 {
            #if os(iOS)
            if shown(card) { break }
            app.swipeDown(velocity: .slow)
            #else
            if card.isHittable { break }
            app.windows.firstMatch.coordinate(withNormalizedOffset: CGVector(dx: 0.7, dy: 0.5))
                .scroll(byDeltaX: 0, deltaY: 250)
            #endif
            Thread.sleep(forTimeInterval: 0.5)
        }
        settle()
        shoot(platform("artifact-card"))
        let fit = app.buttons["Fit width"].firstMatch
        press(card, opening: fit)
        // No viewer, no more of it to see: the rest of the walk still counts.
        guard wait(fit, "artifact viewer's Fit width") else { return }
        // Open in Browser shows for a public link, or on the Mac; this mockup has no link.
        #if os(macOS)
        let labels = ["Zoom out", "Actual size", "Zoom in", "Open in browser"]
        #else
        let labels = ["Zoom out", "Actual size", "Zoom in"]
        #endif
        for label in labels {
            _ = wait(app.buttons[label].firstMatch, "artifact viewer's \(label)")
        }
        settle()
        shoot(platform("artifact"))
        press(app.buttons["Actual size"].firstMatch)
        settle()
        shoot(platform("artifact-actual"))
        #if os(macOS)
        app.typeKey(.escape, modifierFlags: [])
        #else
        press(app.buttons["Close"].firstMatch)
        #endif
        settle()
    }

    /// A task's agents unfolded under its row on the Board, then one of them opened: beside the
    /// list on the Mac, pushed on the iPhone.
    private func agents() {
        let title = "Roll out 30-day log retention"
        guard section("Sessions") else { return }
        let task = row(title)
        guard listed(task, "\(title) on the Board") else { return }
        reveal(task)
        let fold = app.buttons["Agents of \(title)"].firstMatch
        guard wait(fold, "\(title)'s agents") else { return }
        reveal(fold)
        press(fold)
        let child = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Open sub-session: '")).firstMatch
        // A tap while the open session's composer holds the focus can be lost: one more, only
        // while the fold still offers to show them, so a second never folds them away again.
        if !child.waitForExistence(timeout: 3), fold.label.hasPrefix("Show") { press(fold) }
        settle()
        shoot(platform("task-agents"))
        guard wait(child, "a sub-session row") else { return }
        reveal(child)
        press(child)
        settle()
        shoot(platform("task-agent-open"))
    }

    /// Archives a finished task from the Board, which takes its row off, then undoes it: on the
    /// Mac from its context menu and with ⌘Z, then with E three times down finished tasks, each
    /// opening the next task, and ⌘Z; on the iPhone with a swipe and the toast's Undo.
    private func archiving() {
        let title = "Tidy the README badges"
        guard section("Sessions") else { return }
        let task = row(title)
        guard listed(task, "\(title) on the Board") else { return }
        reveal(task)
        #if os(macOS)
        guard archiveFromMenu(task, "Archive in the menu") else { return }
        guard gone(task, "archived from its menu") else { return }
        app.typeKey("z", modifierFlags: .command)
        // A busy machine can drop the keystroke; one undo again while the row is still gone.
        if !task.waitForExistence(timeout: 5) { app.typeKey("z", modifierFlags: .command) }
        guard wait(task, "back with ⌘Z") else { return }
        settle()
        // E three times walks down the list from a finished task: each archive opens the next
        // task, the last the one above it, as it is the list's last. The tasks below it are
        // finished too; a running task's archive is refused.
        let first = row("Pin the Terraform providers")
        guard wait(first, "Pin the Terraform providers on the Board") else { return }
        reveal(first)
        // Opening the task puts its cursor on it, and its composer takes the keyboard; a click on
        // the Board's first row, a day's heading, which opens nothing, gives the keyboard back to
        // the Board, the list that holds the task.
        press(first)
        settle()
        // By the task's title: its row's whole label ends with how long ago it finished, which
        // changes when a minute passes between finding the list and clicking in it.
        let board = app.outlines.containing(NSPredicate(format: "label CONTAINS %@", "Pin the Terraform providers"))
            .firstMatch
        guard wait(board, "the Board's list") else { return }
        board.outlineRows.firstMatch.click()
        var archived = first
        for step in 1...3 {
            guard let next = rowAfter(archived) else { return }
            app.typeKey("e", modifierFlags: [])
            guard gone(archived, "archived with E, \(step)"), selected(next, "next task opened, \(step)") else { return }
            archived = next
        }
        for _ in 1...3 { app.typeKey("z", modifierFlags: .command) }
        _ = wait(first, "back with ⌘Z")
        #else
        task.swipeLeft()
        let archive = app.buttons["Archive"].firstMatch
        guard wait(archive, "swipe's Archive") else { return }
        archive.tap()
        guard undoFromToast("toast's Undo") else { return }
        // Back as the newest task, at the top of the list, which is off the screen from here.
        _ = listed(task, "back with Undo")
        #endif
    }

    #if os(macOS)
    /// The task row that opens once `row` is archived, as its label begins: the one below it,
    /// else the one above.
    private func rowAfter(_ row: XCUIElement) -> XCUIElement? {
        let rows = app.buttons.matching(NSPredicate(format: "label MATCHES '(Working|Waiting for you|Idle), .*'"))
            .allElementsBoundByIndex.sorted { $0.frame.minY < $1.frame.minY }
        guard let index = rows.firstIndex(where: { $0.label == row.label }) else {
            missed.append("\(row.label) among the task rows")
            return nil
        }
        let next = index + 1 < rows.count ? rows[index + 1] : index > 0 ? rows[index - 1] : nil
        guard let next else {
            missed.append("a task after \(row.label)")
            return nil
        }
        // Its state and title: what it is doing and how long ago may change as it opens.
        let prefix = next.label.components(separatedBy: ", ").prefix(2).joined(separator: ", ")
        return app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", prefix + ",")).firstMatch
    }

    /// Whether `row`'s task is the open one; when it is not, records `what` as missed.
    private func selected(_ row: XCUIElement, _ what: String) -> Bool {
        let selected = XCTNSPredicateExpectation(predicate: NSPredicate(format: "isSelected == true"), object: row)
        if XCTWaiter().wait(for: [selected], timeout: 5) == .completed { return true }
        missed.append(what)
        let tree = XCTAttachment(string: app.debugDescription)
        tree.name = "missed \(what)"
        tree.lifetime = .keepAlways
        add(tree)
        return false
    }
    #endif

    /// A project's tasks, as the Board's rows, then archiving one from that list and undoing it
    /// with the toast's Undo: from its context menu on the Mac, with a swipe on the iPhone.
    private func project() {
        #if os(iOS)
        guard section("Projects") else { return }
        let project = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'api'")).firstMatch
        guard wait(project, "api in Projects") else { return }
        press(project)
        #else
        guard section("api") else { return }
        #endif
        let title = "Rate-limit the public API per key"
        let task = row(title)
        guard wait(task, "\(title) in api") else { return }
        settle()
        shoot(platform("project"))
        reveal(task)
        #if os(macOS)
        guard archiveFromMenu(task, "Archive in the menu in api") else { return }
        #else
        task.swipeLeft()
        let archive = app.buttons["Archive"].firstMatch
        guard wait(archive, "swipe's Archive in api") else { return }
        archive.tap()
        #endif
        guard undoFromToast("toast's Undo in api") else { return }
        _ = wait(task, "back in api with Undo")
    }

    /// Presses the Undo of the toast an archive just put up. The toast is up for five seconds and
    /// each step of the test takes one or two of them, so nothing is checked before it: the
    /// toast says the task was archived.
    private func undoFromToast(_ what: String) -> Bool {
        let undo = app.buttons["Undo"].firstMatch
        guard undo.exists || wait(undo, what) else { return false }
        press(undo)
        return true
    }

    #if os(macOS)
    /// Archives a task from its row's context menu. The check its row shows on hover is out of
    /// reach: the test's pointer moves without the events that make the row show it.
    private func archiveFromMenu(_ task: XCUIElement, _ what: String) -> Bool {
        task.rightClick()
        let archive = app.menuItems["Archive"].firstMatch
        guard wait(archive, what) else { return false }
        archive.click()
        return true
    }
    #endif

    /// Whether `element` goes within a few seconds; when it does not, records `what` as missed.
    private func gone(_ element: XCUIElement, _ what: String) -> Bool {
        let gone = XCTNSPredicateExpectation(predicate: NSPredicate(format: "exists == false"), object: element)
        if XCTWaiter().wait(for: [gone], timeout: 5) == .completed { return true }
        missed.append(what)
        let tree = XCTAttachment(string: app.debugDescription)
        tree.name = "missed \(what)"
        tree.lifetime = .keepAlways
        add(tree)
        return false
    }

    /// Integrations: one row per integration, opened from its own sidebar row, on the iPhone
    /// from Hub, then Slack's page with the demo's bots, `trash-can`'s page, then Add Bot's steps from Slack's
    /// Add. The demo's bots wait for a hub, so none reaches Slack.
    private func integrations() {
        guard openIntegrations() else { return }
        let slack = app.descendants(matching: .any)["integration-slack"].firstMatch
        guard wait(slack, "Slack in Integrations") else { return }
        settle()
        shoot(platform("integrations"))
        press(slack)
        let bot = app.descendants(matching: .any)["bot-trash-can"].firstMatch
        guard wait(bot, "trash-can on Slack's page") else { return }
        settle()
        shoot(platform("integrations-slack"))
        press(bot)
        let sam = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Sam'")).firstMatch
        guard wait(sam, "trash-can's people") else { return }
        settle()
        shoot(platform("bot"))
        // A person's sheet: their member ID and the four switches behind their role.
        press(sam)
        if wait(app.staticTexts["U04SAM0001"].firstMatch, "Sam's sheet") {
            settle()
            shoot(platform("bot-person"))
            dismiss()
        }
        #if os(macOS)
        // Back by the page's own back button, at its top-left, which names where it goes.
        let pageBack = app.buttons["page-back"].firstMatch
        if wait(pageBack, "the bot page's back button") {
            press(pageBack)
            settle()
        } else {
            back()
        }
        #else
        back()
        // A simulator can lose the tap: once more, only while the bot's page is still the one open.
        if !app.descendants(matching: .any)["add-bot"].firstMatch.waitForExistence(timeout: 5), sam.exists { back() }
        #endif
        let add = app.descendants(matching: .any)["add-bot"].firstMatch
        guard wait(add, "Slack's Add") else { return }
        press(add, opening: app.descendants(matching: .any)["bot-name"].firstMatch)
        // Return would press the sheet's default button on the Mac; on the iPhone it puts the
        // keyboard away.
        #if os(macOS)
        type("trip1-team", into: "bot-name")
        #else
        type("trip1-team\n", into: "bot-name")
        #endif
        settle()
        shoot(platform("add-bot"))
        dismiss()
    }

    private func openIntegrations() -> Bool {
        #if os(iOS)
        if !pad {
            guard hubSection("Overview") else { return false }
            let link = app.descendants(matching: .any)["integrations-link"].firstMatch
            guard wait(link, "Integrations link") else { return false }
            uncover(link)
            reveal(link)
            press(link)
            return true
        }
        #endif
        return section("Integrations")
    }

    /// The Skills page: the library, a switch per machine, one skill off on `studio`.
    private func skills() {
        // Skills is Hub's Overview's: a button in its header on the Mac and iPad, a link on the
        // iPhone, whose Hub tab keeps the section it last showed.
        guard hubSection("Overview") else { return }
        let link = app.descendants(matching: .any)["skills-link"].firstMatch
        guard wait(link, "Skills link") else { return }
        #if os(iOS)
        // On the iPhone the link is a row under Hub's pinned tabs; elsewhere it's in the header.
        uncover(link)
        #endif
        reveal(link)
        press(link)
        guard wait(app.staticTexts["review-pr"].firstMatch, "the skill library") else { return }
        settle()
        shoot(platform("skills"))
    }

    #if os(iOS)
    /// A shell in a session's worktree, from the session's menu, with a command run in it.
    private func terminal() {
        guard open("Roll out 30-day log retention") else { return }
        let menu = app.buttons["Session actions"].firstMatch
        guard wait(menu, "Session actions") else { return }
        press(menu)
        let item = app.buttons["Terminal"].firstMatch
        guard wait(item, "Terminal in Session Actions") else { return }
        press(item)
        let terminal = app.descendants(matching: .any)["session-terminal"].firstMatch
        guard wait(terminal, "session terminal") else { return }
        press(terminal)
        settle()
        // The prompt would name the machine running the demo and its user.
        app.typeText("PS1='devbox:log-retention $ '; clear\n")
        app.typeText("git status && git log --oneline --decorate -3\n")
        settle()
        shoot("ios-terminal")
    }
    #endif

    /// The Providers page, adding accounts on `devbox` (a login that runs in Activity, a second
    /// one cancelled there) and the machine's settings, then Update All.
    private func providers() {
        guard hubSection("Providers") else { return }
        settle()
        shoot(platform("providers"))
        mcpServers()
        guard openAddAccount() else { return }
        // Every machine it can be added on starts ticked; the rest say why not.
        shoot(platform("add-account-form"))
        onlyOnDevbox()
        // Logging in closes the sheet: each machine's login runs in Activity, which needs you.
        let start = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Sign in on'")).firstMatch
        guard wait(start, "Sign in on") else { return dismiss() }
        press(start)
        settle()
        guard openActivity() else { return }
        shoot(platform("activity-login"), screen: true)
        let login = job("job-add-claude")
        guard wait(login, "Claude login in Activity") else { return closeActivity() }
        press(login)
        let terminal = app.descendants(matching: .any)["job-terminal"].firstMatch
        guard wait(terminal, "login terminal") else { return closeActivity() }
        #if os(iOS)
        // The phone cancels it.
        cancelLogin(named: "claude")
        closeActivity()
        #else
        // The fake login: Enter answers its prompt, and the account is added.
        press(terminal)
        app.typeKey(.return, modifierFlags: [])
        // The account in the Providers page's list, behind Activity.
        let account = app.buttons["providers.accounts.claude/id:claude"].firstMatch
        // A busy machine can drop the Return; the prompt still waits for one.
        if !account.waitForExistence(timeout: 15), terminal.exists {
            press(terminal)
            app.typeKey(.return, modifierFlags: [])
        }
        if wait(account, "Account added") {
            settle()
            shoot("mac-activity-login-added", screen: true)
        }
        closeActivity()
        // A second login, for Codex, cancelled from its detail. Its id is `codex-2`, as devbox
        // has a `codex` account already.
        if openAddAccount() {
            let codex = app.radioButtons["Codex"].firstMatch
            if wait(codex, "Codex choice") { press(codex) }
            onlyOnDevbox()
            if wait(start, "Sign in on, for Codex") {
                press(start)
                settle()
            }
            if openActivity() {
                let second = job("job-add-codex")
                if wait(second, "Codex login in Activity") {
                    press(second)
                    cancelLogin(named: "codex-2")
                }
                closeActivity()
            }
        }
        if let machine = hubMachine("devbox") {
            press(machine)
            settle()
            shoot("mac-machine-settings")
            // Its MCP servers, below the accounts and CLIs, from the page's section index.
            let mcp = app.buttons["section-index-MCP servers"].firstMatch
            if wait(mcp, "MCP servers in the section index") {
                press(mcp)
                settle()
                shoot("mac-machine-settings-mcp")
            }
            // Its backup to the demo's hub and its switches.
            let backup = app.buttons["section-index-Backup"].firstMatch
            if wait(backup, "Backup in the section index") {
                press(backup)
                let switches = app.staticTexts["Back up sessions"].firstMatch
                if wait(switches, "Back up sessions switch") {
                    settle()
                    shoot("mac-machine-backup")
                }
            }
            back()
        }
        // laptop, where the user is a member: no account, CLI or limit to change.
        if let laptop = hubMachine("laptop") {
            press(laptop)
            settle()
            shoot("mac-machine-member")
            back()
        }
        updateAll()
        #endif
    }

    #if os(macOS)
    /// Update All on the Providers page: one installer at a time per machine, so studio's Codex
    /// waits for its Claude while devbox's runs; each ends with its outcome, and the detail of
    /// Claude's shows the warning read out of its installer, then its terminal.
    private func updateAll() {
        guard hubSection("Providers") else { return }
        let update = app.buttons.matching(NSPredicate(format: "label BEGINSWITH[c] 'update all ('")).firstMatch
        guard wait(update, "Update all") else { return }
        press(update)
        guard openActivity() else { return }
        let queued = app.descendants(matching: .any).matching(NSPredicate(
            format: "identifier == 'job-install-codex-studio' AND label ENDSWITH ', Queued'")).firstMatch
        if wait(queued, "studio's Codex queued") { shoot("mac-activity-queued", screen: true) }
        // Claude's demo installer takes 90 seconds, so the three end within two minutes;
        // Activity's chip stops counting once they have. A popover open that long drops out of
        // the view tree, though it stays on screen, so the chip, in the window, says when they
        // are done, and Activity opens afresh to be used. A busy runner can take twice that.
        guard wait(activityIdle(), "updates done", timeout: 240) else { return closeActivity() }
        let chip = app.descendants(matching: .any)["activity"].firstMatch
        if chip.isSelected {
            press(chip)
            settle()
        }
        press(chip)
        settle()
        let claude = job("job-install-claude-studio")
        // The chip can still hold a popover that left the tree; the press then closed it.
        if !app.popovers.firstMatch.waitForExistence(timeout: 3) {
            press(chip)
            settle()
        }
        shoot("mac-activity-done", screen: true)
        guard wait(claude, "Claude on studio updated") else { return closeActivity() }
        press(claude)
        if wait(app.descendants(matching: .any)["job-terminal"].firstMatch, "update terminal") {
            settle()
            shoot("mac-activity-detail", screen: true)
        }
        closeActivity()
    }
    #endif

    /// A static text that says `text`: its label on the iPhone, its value on the Mac. Only static
    /// texts are asked: a terminal's value is all its text, too slow to compare.
    private func text(_ text: String) -> XCUIElement {
        #if os(macOS)
        app.staticTexts.matching(NSPredicate(format: "value == %@", text)).firstMatch
        #else
        app.staticTexts[text].firstMatch
        #endif
    }

    /// A job's row in Activity, by the start of its id: `job-add-claude` for any machine.
    private func job(_ id: String) -> XCUIElement {
        app.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH %@", id)).firstMatch
    }

    /// Opens Activity: the header chip's popover on the Mac, the toolbar's sheet on the iPhone.
    private func openActivity() -> Bool {
        let chip = app.descendants(matching: .any)["activity"].firstMatch
        guard wait(chip, "Activity") else { return false }
        press(chip)
        settle()
        return true
    }

    #if os(macOS)
    /// Activity's chip once no job runs or needs you: it no longer counts any.
    private func activityIdle() -> XCUIElement {
        app.descendants(matching: .any).matching(NSPredicate(format: "identifier == 'activity' AND label == 'Activity'"))
            .firstMatch
    }
    #endif

    private func closeActivity() {
        #if os(macOS)
        // Escape would go to a focused terminal; a click outside the popover closes it, on the
        // sidebar's empty space under the projects, as a page's rows reach any spot of the pane.
        app.windows.firstMatch.coordinate(withNormalizedOffset: CGVector(dx: 0.08, dy: 0.75)).click()
        settle()
        #else
        // A swipe while a login's terminal holds the keyboard can put the keyboard away and leave
        // the sheet up: the sheet is pulled down by its top until its terminal and list are gone.
        for _ in 0..<3 {
            app.swipeDown(velocity: .fast)
            settle()
            let terminal = app.descendants(matching: .any)["job-terminal"].firstMatch
            guard terminal.exists || app.buttons["Copy log"].firstMatch.exists
                || app.navigationBars["Activity"].exists else { return }
            let top = app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.07))
            top.press(forDuration: 0.1, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.98)))
            settle()
        }
        #endif
    }

    /// Cancels the login whose detail is open, from its Cancel Login button, and waits for it to
    /// say it stopped.
    private func cancelLogin(named id: String) {
        let cancel = app.buttons.matching(NSPredicate(format: "label == %@", "Cancel login \(id)")).firstMatch
        guard wait(cancel, "Cancel login \(id)") else { return }
        press(cancel)
        // A press while the terminal takes the keyboard can land as the layout moves and open
        // nothing; one more opens the confirmation.
        if !confirmation().waitForExistence(timeout: 3) { press(cancel) }
        settle()
        shoot(platform("cancel-login"), screen: true)
        confirmCancel()
        // Its detail says so on the iPhone; on the Mac, Activity's chip stops counting it.
        #if os(macOS)
        let stopped = wait(activityIdle(), "cancelled login stopped")
        #else
        let stopped = wait(text("Stopped"), "cancelled login stopped")
        #endif
        if stopped {
            settle()
            shoot(platform("cancel-login-ended"), screen: true)
        }
    }

    /// The MCP servers on the Providers page: the list, adding one to every machine, editing
    /// one with a header, and importing a README's JSON.
    private func mcpServers() {
        let github = app.descendants(matching: .any)["mcp-server-github"].firstMatch
        #if os(iOS)
        // The table makes its rows as they scroll in, and the phone's screen ends above it.
        for _ in 0..<6 where !github.exists {
            app.swipeUp(velocity: .slow)
            Thread.sleep(forTimeInterval: 0.5)
        }
        #endif
        guard wait(github, "MCP servers") else { return }
        reveal(github)
        settle()
        shoot(platform("mcp-servers"))
        let add = app.buttons["Add MCP server"].firstMatch
        if wait(add, "Add MCP server") {
            press(add, opening: app.descendants(matching: .any)["mcp-name"].firstMatch)
            fillNotion()
            shoot(platform("mcp-add"))
            let save = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Add to'")).firstMatch
            if wait(save, "Add to machines") { press(save) }
            settle()
        }
        let linear = app.descendants(matching: .any)["mcp-server-linear"].firstMatch
        if wait(linear, "linear server") {
            reveal(linear)
            if shown(linear) {
                press(linear)
                settle()
                shoot(platform("mcp-edit"))
            } else {
                // A sheet that couldn't save (its name lost to a banner) stays over the row.
                missed.append("linear server shown")
            }
            dismiss()
        }
        let paste = app.buttons["Paste JSON"].firstMatch
        if wait(paste, "Paste JSON") {
            reveal(paste)
            press(paste, opening: app.descendants(matching: .any)["mcp-json"].firstMatch)
            type(#"{"mcpServers": {"filesystem": {"command": "npx", "args": ["-y", "@modelcontextprotocol/server-filesystem", "/srv/shared"]}, "context7": {"type": "http", "url": "https://mcp.context7.com/mcp"}}}"#,
                 into: "mcp-json")
            settle()
            shoot(platform("mcp-import"))
            let importing = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Import 2'")).firstMatch
            if wait(importing, "Import 2 servers") { press(importing) }
            settle()
            let imported = app.descendants(matching: .any)["mcp-server-context7"].firstMatch
            if wait(imported, "imported server") {
                reveal(imported)
                settle()
                shoot(platform("mcp-imported"))
            }
        }
    }

    /// Answers the Cancel Login confirmation.
    private func confirmCancel() {
        let confirm = confirmation()
        guard wait(confirm, "Cancel Login confirmation") else { return }
        // The popover can still be moving into place, over a terminal that has the keyboard, so
        // a press can miss it and leave it open over every screen after: press until it closes.
        for _ in 0..<3 where confirm.exists {
            for _ in 0..<10 where !confirm.isHittable { Thread.sleep(forTimeInterval: 0.3) }
            press(confirm)
            settle()
        }
    }

    /// The Cancel Login confirmation's button.
    private func confirmation() -> XCUIElement {
        app.buttons.matching(NSPredicate(format: "label == 'Cancel login'")).firstMatch
    }

    /// Types `text` into the field with accessibility id `field`, once it has the keyboard: a
    /// field that just appeared may still be moving into place when first pressed.
    /// The simulator's own banners (iOS's "Ready for Apple Intelligence") can take the keys
    /// meant for `field` and leave it empty; it is typed into again once the banner has gone.
    private func type(_ text: String, into field: String) {
        let input = app.descendants(matching: .any)[field].firstMatch
        guard wait(input, field) else { return }
        for attempt in 0..<3 {
            if attempt > 0 { Thread.sleep(forTimeInterval: 5) }
            // A form drawn afresh can take the field away meanwhile: the caller sees it unfilled.
            guard input.exists else { return }
            press(input)
            for _ in 0..<6 where input.exists && (input.value(forKey: "hasKeyboardFocus") as? Bool) != true {
                Thread.sleep(forTimeInterval: 0.5)
                press(input)
            }
            guard input.exists else { return }
            input.typeText(text)
            // Return can close the form the field is in: gone, it took the text.
            if !input.exists || !isEmpty(input) { return }
        }
        missed.append("typing into \(field)")
    }

    /// Fills Add MCP server in for notion, over HTTP. On the iPhone the form can be drawn afresh
    /// a moment after the keyboard goes away, losing what was typed (the Providers page is a
    /// list, whose row presents the sheet), so it is checked and filled in again.
    private func fillNotion() {
        let name = app.descendants(matching: .any)["mcp-name"].firstMatch
        let url = app.descendants(matching: .any)["mcp-url"].firstMatch
        let http = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'HTTP'")).firstMatch
        for _ in 0..<3 {
            guard name.waitForExistence(timeout: 5) else { break }
            // Return puts the keyboard away, so the sheet holds still while the transport changes
            // and the URL field takes the next press.
            if name.value as? String != "notion" {
                type("notion\n", into: "mcp-name")
                // A redraw follows the keyboard's going away: let it come before the transport.
                settle()
            }
            if !url.exists, http.waitForExistence(timeout: 5) { press(http) }
            settle()
            if url.waitForExistence(timeout: 5), (url.value as? String)?.contains("notion.com") != true {
                type("https://mcp.notion.com/mcp", into: "mcp-url")
            }
            settle()
            if name.exists, name.value as? String == "notion", url.exists,
               (url.value as? String)?.contains("notion.com") == true { return }
        }
        missed.append("notion filled in")
    }

    /// Whether a text field holds nothing: no value, or only its placeholder.
    private func isEmpty(_ input: XCUIElement) -> Bool {
        let value = input.value as? String ?? ""
        return value.isEmpty || value == input.placeholderValue
    }

    /// Opens Add Account and picks `devbox` when it asks for a machine.
    private func openAddAccount() -> Bool {
        let add = app.buttons.matching(NSPredicate(format: "label ==[c] 'add account'")).firstMatch
        guard wait(add, "Add account") else { return false }
        // A click that only closes an open popover leaves the sheet shut; press it again then.
        let sheet = app.descendants(matching: .any)["account-label"].firstMatch
        for _ in 0..<2 where !sheet.exists {
            press(add)
            settle()
        }
        return wait(sheet, "Add Account sheet")
    }

    /// Unticks the Add Account sheet's other machines, so the login runs on `devbox` alone.
    private func onlyOnDevbox() {
        for name in ["studio", "laptop"] {
            let row = app.descendants(matching: .any)["account-machine-\(name)"].firstMatch
            if row.waitForExistence(timeout: 2), row.isEnabled { press(row) }
        }
        settle()
    }

    private func platform(_ name: String) -> String {
        #if os(macOS)
        "mac-\(name)"
        #else
        pad ? "ipad-\(name)" : "ios-\(name)"
        #endif
    }

    private func finish() {
        XCTAssertTrue(missed.isEmpty, "could not reach: \(missed.joined(separator: ", "))")
    }

    /// Opens the session titled `title` from the Board, scrolling its row into view.
    private func open(_ title: String) -> Bool {
        _ = section("Sessions")
        let row = row(title)
        guard listed(row, title) else { return false }
        reveal(row)
        press(row)
        #if os(iOS)
        // A tap while the Board still settles can be lost; the session's composer says it opened.
        // The row is tapped again by its point: asked whether it's hittable while the session
        // slides in, XCTest fails the run on its activation point.
        let composer = app.descendants(matching: .any)["composer"].firstMatch
        if !composer.waitForExistence(timeout: 5), row.exists, app.windows.firstMatch.frame.contains(row.frame) {
            row.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
        }
        #endif
        settle()
        return true
    }

    /// Whether the Board lists `row`; when it does not, records `what` as missed. The iPhone's
    /// list holds only the rows near the screen, so the walk scrolls to find one further off: down
    /// first, then back up. A row it holds under the navigation bar, the requests pinned over the
    /// Board or the tab bar counts as hittable, yet a tap on it goes to them: the walk scrolls that
    /// one out from under it.
    private func listed(_ row: XCUIElement, _ what: String) -> Bool {
        #if os(iOS)
        for step in 0..<10 {
            let middle = row.waitForExistence(timeout: 3) ? row.frame.midY : nil
            let bar = app.navigationBars.firstMatch, tabs = app.tabBars.firstMatch
            // The requests pinned over the list cover its top as the bar does.
            let pinned = app.descendants(matching: .any)["needs-you"].firstMatch
            let top = max(bar.exists ? bar.frame.maxY : 0, pinned.exists ? pinned.frame.maxY : 0)
            // The agent's line sits over the tab bar.
            let line = app.descendants(matching: .any)["agent-line"].firstMatch
            let bottom = min(tabs.exists ? tabs.frame.minY : .infinity, line.exists ? line.frame.minY : .infinity)
            if let middle, middle > top, middle < bottom { break }
            let down = middle.map { $0 > bottom } ?? (step < 4)
            if down { app.swipeUp(velocity: .slow) } else { app.swipeDown(velocity: .slow) }
        }
        return wait(row, what, timeout: 3)
        #else
        return wait(row, what)
        #endif
    }

    /// Scrolls until `element` can be pressed: on the iPhone and iPad down first, then back up; on
    /// the Mac the list that holds it, towards it.
    private func reveal(_ element: XCUIElement) {
        for step in 0..<12 where !shown(element) {
            #if os(iOS)
            if step < 4 { app.swipeUp(velocity: .slow) } else { app.swipeDown(velocity: .slow) }
            #else
            let list = scrollViews(holding: element).last ?? app.scrollViews.firstMatch
            let frame = list.frame
            let down = element.exists ? element.frame.midY > frame.midY : step < 4
            // No further than half its height, so the element is not scrolled past.
            let distance = min(250, frame.height / 2)
            list.scroll(byDeltaX: 0, deltaY: down ? -distance : distance)
            #endif
            Thread.sleep(forTimeInterval: 0.5)
        }
    }

    /// Whether `element` is on screen. On the Mac by its frame: asked whether a row of the MCP
    /// servers' table is hittable, XCTest failed to map the point it hit. In the window's frame is
    /// not enough: a row scrolled out of its list still has a frame there, under what is above the
    /// list, and a click on it goes to that. So its middle, where a click lands, is in its list too.
    private func shown(_ element: XCUIElement) -> Bool {
        #if os(macOS)
        guard element.exists else { return false }
        let frame = element.frame
        let middle = CGPoint(x: frame.midX, y: frame.midY)
        return app.windows.firstMatch.frame.contains(frame)
            && scrollViews(holding: element).allSatisfy { $0.frame.contains(middle) }
        #else
        // Asked about a row in a list still gliding after a swipe, XCTest fails the whole test on
        // its activation point: it comes to rest first.
        var frame: CGRect?
        for _ in 0..<10 {
            // A row that has left its list has no snapshot, where asking for its frame would fail.
            guard let now = (try? element.snapshot())?.frame else { return false }
            if now == frame { break }
            frame = now
            Thread.sleep(forTimeInterval: 0.3)
        }
        return element.isHittable
        #endif
    }

    #if os(macOS)
    /// The scroll views `element` is in, the innermost last. By its identifier, else its label up
    /// to the last part, which for a task's row is how long ago it changed.
    private func scrollViews(holding element: XCUIElement) -> [XCUIElement] {
        guard element.exists else { return [] }
        let type = element.elementType.rawValue
        let same: NSPredicate
        if element.identifier.isEmpty {
            let parts = element.label.components(separatedBy: ", ")
            let label = parts.count > 1 ? parts.dropLast().joined(separator: ", ") : element.label
            same = NSPredicate(format: "elementType == %lu AND label BEGINSWITH %@", type, label)
        } else {
            same = NSPredicate(format: "elementType == %lu AND identifier == %@", type, element.identifier)
        }
        return app.scrollViews.containing(same).allElementsBoundByIndex
    }
    #endif

    /// Switches to the section named `name`: a tab on the iPhone, a sidebar row on the iPad and the Mac, found
    /// by its label: the name in the rail, with a count after it in the sidebar.
    private func section(_ name: String) -> Bool {
        #if os(iOS)
        if pad {
            let row = app.buttons.matching(NSPredicate(
                format: "label == %@ OR label BEGINSWITH %@", name, "\(name), ")).firstMatch
            guard wait(row, "\(name) in the sidebar") else { return false }
            row.tap()
            settle()
            return true
        }
        // Back from a session to the list, with the edge swipe: a session hides the tab bar.
        for _ in 0..<3 where app.descendants(matching: .any)["composer"].exists {
            let edge = app.coordinate(withNormalizedOffset: CGVector(dx: 0.01, dy: 0.5))
            edge.press(forDuration: 0.1, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.9, dy: 0.5)))
            settle()
        }
        let tab = app.tabBars.buttons[name].firstMatch
        guard wait(tab, "\(name) tab") else { return false }
        tab.tap()
        // A tap while a toast still animates away can be lost: the tab says when it took.
        for _ in 0..<2 where !tab.isSelected {
            settle()
            tab.tap()
        }
        #else
        let row = app.buttons.matching(NSPredicate(
            format: "label == %@ OR label BEGINSWITH %@", name, "\(name), ")).firstMatch
        guard wait(row, "\(name) in the sidebar") else { return false }
        row.click()
        #endif
        settle()
        return true
    }

    /// Hub's `name` section, from the tabs over it.
    private func hubSection(_ name: String) -> Bool {
        guard section("Hub") else { return false }
        let tab = app.descendants(matching: .any)["hub-area-tabs"].firstMatch
            .descendants(matching: .any).matching(NSPredicate(format: "label == %@", name)).firstMatch
        guard wait(tab, "Hub's \(name) tab") else { return false }
        press(tab)
        settle()
        return true
    }

    #if os(iOS)
    /// Scrolls `element` out from under Hub's tabs, pinned over its sections. A section keeps
    /// where it was scrolled to, and a row under the tabs counts as hittable, yet a tap on it
    /// goes elsewhere.
    private func uncover(_ element: XCUIElement) {
        let tabs = app.descendants(matching: .any)["hub-area-tabs"].firstMatch
        for _ in 0..<6 where element.exists && tabs.exists && element.frame.minY < tabs.frame.maxY {
            app.swipeDown()
            Thread.sleep(forTimeInterval: 0.5)
        }
    }
    #endif

    /// A session's row: one button labelled with its state, title, age and activity.
    private func row(_ title: String) -> XCUIElement {
        app.buttons.matching(NSPredicate(format: "label CONTAINS %@", ", \(title),")).firstMatch
    }

    /// Whether `element` shows up; when it does not, records `what` as missed with the tree.
    private func wait(_ element: XCUIElement, _ what: String, timeout: TimeInterval = 15) -> Bool {
        if element.waitForExistence(timeout: timeout) { return true }
        missed.append(what)
        let tree = XCTAttachment(string: app.debugDescription)
        tree.name = "missed \(what)"
        tree.lifetime = .keepAlways
        add(tree)
        return false
    }

    private func press(_ element: XCUIElement) {
        #if os(macOS)
        element.click()
        #else
        element.tap()
        #endif
    }

    /// Presses `element` until `sheet`, something in the sheet or viewer it opens, shows: a
    /// simulator can lose a tap on a button in plain sight, on a page at rest. Once the sheet
    /// covers `element`, it is left alone.
    private func press(_ element: XCUIElement, opening sheet: XCUIElement) {
        press(element)
        for _ in 0..<2 where !sheet.waitForExistence(timeout: 5) {
            #if os(iOS)
            guard element.isHittable else { return }
            #else
            guard !app.sheets.firstMatch.exists else { return }
            #endif
            press(element)
        }
    }

    /// Closes the sheet on screen.
    private func dismiss() {
        #if os(macOS)
        // A sheet's close button: Escape would go to a focused terminal, or a focused field,
        // instead. A query can time out on a busy window, so it is waited for and tried again
        // until the sheet is gone.
        let sheet = app.sheets.firstMatch
        for _ in 0..<3 where sheet.exists {
            let close = sheet.buttons["Close"].firstMatch
            if close.waitForExistence(timeout: 5) { close.click() } else { app.typeKey(.escape, modifierFlags: []) }
            settle()
        }
        if sheet.exists { missed.append("the sheet closed") }
        #else
        // A sheet the height of the screen scrolls its form under a swipe: its Close, when it
        // has one, closes it. The sheet's comes last in the tree, after the page's.
        if let close = app.buttons.matching(NSPredicate(format: "label == 'Close'")).allElementsBoundByIndex.last, close.isHittable {
            close.tap()
        } else {
            app.swipeDown(velocity: .fast)
        }
        settle()
        #endif
    }

    /// Back from a page: ⌘[ on the Mac, the navigation bar's back button on the iPhone.
    private func back() {
        #if os(macOS)
        app.typeKey("[", modifierFlags: .command)
        #else
        app.navigationBars.buttons.element(boundBy: 0).tap()
        #endif
        settle()
    }

    /// Lets animations and the transcript's scroll finish.
    private func settle() {
        Thread.sleep(forTimeInterval: 1.5)
    }

    #if os(macOS)
    /// Answers macOS's "find devices on local networks" prompt, which shows over the app at some
    /// point after it first reaches a machine.
    private func allowLocalNetwork() {
        let allow = XCUIApplication(bundleIdentifier: "com.apple.UserNotificationCenter").buttons["Allow"].firstMatch
        guard allow.exists else { return }
        allow.click()
        settle()
    }

    /// Hub's Machines' row for the machine named `name`, scrolled into sight.
    private func hubMachine(_ name: String) -> XCUIElement? {
        guard hubSection("Machines") else { return nil }
        let machine = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", name)).firstMatch
        guard wait(machine, "\(name) in Hub") else { return nil }
        reveal(machine)
        return machine
    }
    #endif

    /// `screen` takes the whole screen, for what shows outside the window, such as a popover.
    private func shoot(_ name: String, screen: Bool = false) {
        #if os(macOS)
        allowLocalNetwork()
        let screenshot = screen ? XCUIScreen.main.screenshot() : app.windows.firstMatch.screenshot()
        #else
        let screenshot = XCUIScreen.main.screenshot()
        #endif
        let attachment = XCTAttachment(screenshot: screenshot)
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
    }

    #if os(macOS)
    /// Drags the window's bottom-right corner until the window is `size`, or as large as the
    /// screen allows, its top-left corner first moved to the screen's.
    private func resize(to size: CGSize) {
        let window = app.windows.firstMatch
        guard window.waitForExistence(timeout: 10) else { return }
        // The top bar is where the window drags from.
        let bar = window.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0)).withOffset(CGVector(dx: 0, dy: 10))
        bar.press(forDuration: 0.2, thenDragTo: bar.withOffset(CGVector(dx: -window.frame.minX, dy: 40 - window.frame.minY)))
        let frame = window.frame
        let corner = window.coordinate(withNormalizedOffset: .zero)
            .withOffset(CGVector(dx: frame.width - 2, dy: frame.height - 2))
        corner.press(forDuration: 0.2, thenDragTo: window.coordinate(withNormalizedOffset: .zero)
            .withOffset(CGVector(dx: size.width - 2, dy: size.height - 2)))
        let info = XCTAttachment(string: "window \(frame) → \(window.frame)")
        info.name = "window"
        info.lifetime = .keepAlways
        add(info)
    }
    #endif
}
