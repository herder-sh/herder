import XCTest

/// A long session opens at its end and follows a turn that streams; scrolled up, by a little
/// or further up, what comes keeps the reader's place, with a round arrow that takes them back
/// to the end. On the owner's iPhone, a session that streamed took them back to its end after
/// their first 50 points up. Against `fake_daemon --long`, whose link and passkey a profile of
/// its own joins: pass them to `xcodebuild test` as `TEST_RUNNER_HERDER_LONG_LINK` and
/// `TEST_RUNNER_HERDER_LONG_PASSKEY`. Skipped without them.
final class TranscriptScrollUITests: XCTestCase {
    /// Comment, in the edit menu over a selection in what the agent wrote, opens a field for it at
    /// the selection; the comment then waits in the composer. Named to run before the tests that
    /// leave the session streaming.
    @MainActor
    func testACommentOnAPassageWaitsInTheComposer() throws {
        let environment = ProcessInfo.processInfo.environment
        guard let link = environment["HERDER_LONG_LINK"], let passkey = environment["HERDER_LONG_PASSKEY"],
              !link.isEmpty, !passkey.isEmpty else {
            throw XCTSkip("needs HERDER_LONG_LINK and HERDER_LONG_PASSKEY")
        }
        let app = XCUIApplication()
        app.launchEnvironment["HERDER_PROFILE"] = "transcript-comment-\(UUID().uuidString)"
        app.launchEnvironment["HERDER_FAKE_FLEET"] = link
        app.launchEnvironment["HERDER_FAKE_PASSKEY"] = passkey
        app.launch()
        XCTAssertTrue(app.tabBars.buttons["Sessions"].waitForExistence(timeout: 30))
        let session = app.buttons.matching(NSPredicate(format: "label CONTAINS 'A long transcript,'")).firstMatch
        XCTAssertTrue(session.waitForExistence(timeout: 30))
        session.tap()
        let rounds = app.textViews.matching(NSPredicate(format: "value BEGINSWITH 'Round '"))
        XCTAssertTrue(rounds.firstMatch.waitForExistence(timeout: 10))
        // Once the session has slid in.
        sleep(2)
        let message = try XCTUnwrap(rounds.allElementsBoundByIndex.last(where: \.isHittable), "no message in view")

        // On its first word. Up to three times, as in `TranscriptCopyUITests`.
        let comment = app.menuItems["Comment"]
        for _ in 0..<3 where !comment.exists {
            message.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: 20, dy: 10)).press(forDuration: 1)
            _ = comment.waitForExistence(timeout: 3)
        }
        XCTAssertTrue(comment.exists, "the edit menu has no Comment")
        comment.tap()
        let field = app.descendants(matching: .any)["passage-comment-field"].firstMatch
        XCTAssertTrue(field.waitForExistence(timeout: 10), "no field to comment in")
        field.tap()
        field.typeText("Say it louder")
        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.name = "Comment on a passage"
        shot.lifetime = .keepAlways
        add(shot)
        app.buttons["add-passage-comment"].tap()
        XCTAssertTrue(field.waitForNonExistence(timeout: 10), "the field stayed open")
        let waits = app.staticTexts["Say it louder"]
        XCTAssertTrue(waits.waitForExistence(timeout: 10), "the comment is not in the composer")
        // Taken out, and the draft without it saved: every profile shares the drafts, and the next
        // test's prompt to this session went with the comment.
        app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Remove comment'")).firstMatch.tap()
        XCTAssertTrue(waits.waitForNonExistence(timeout: 10), "the comment stayed in the composer")
        sleep(2)
    }

    @MainActor
    func testALongSessionOpensAtItsEndAndKeepsTheReadersPlace() throws {
        let environment = ProcessInfo.processInfo.environment
        guard let link = environment["HERDER_LONG_LINK"], let passkey = environment["HERDER_LONG_PASSKEY"],
              !link.isEmpty, !passkey.isEmpty else {
            throw XCTSkip("needs HERDER_LONG_LINK and HERDER_LONG_PASSKEY")
        }
        let app = XCUIApplication()
        app.launchEnvironment["HERDER_PROFILE"] = "transcript-scroll-\(UUID().uuidString)"
        app.launchEnvironment["HERDER_FAKE_FLEET"] = link
        app.launchEnvironment["HERDER_FAKE_PASSKEY"] = passkey
        app.launch()
        XCTAssertTrue(app.tabBars.buttons["Sessions"].waitForExistence(timeout: 30))

        let session = app.buttons.matching(NSPredicate(format: "label CONTAINS 'A long transcript,'")).firstMatch
        XCTAssertTrue(session.waitForExistence(timeout: 30))
        session.tap()
        let transcript = app.descendants(matching: .any)["transcript"].firstMatch
        let composer = app.descendants(matching: .any)["composer"].firstMatch
        XCTAssertTrue(composer.waitForExistence(timeout: 10))
        let pill = app.buttons["transcript-new"]
        let rounds = app.textViews.matching(NSPredicate(format: "value BEGINSWITH 'Round '"))
        XCTAssertTrue(rounds.firstMatch.waitForExistence(timeout: 10))

        composer.tap()
        composer.typeText("Stream more rounds.")
        // Dismiss the keyboard while the transcript is idle. Once rounds arrive every 200 ms,
        // XCTest can time out taking an accessibility snapshot to check whether it went away.
        for _ in 0..<3 where app.keyboards.firstMatch.exists {
            transcript.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.92))
                .press(forDuration: 0.1, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.98)))
            _ = app.keyboards.firstMatch.waitForNonExistence(timeout: 10)
        }
        XCTAssertFalse(app.keyboards.firstMatch.exists, "the keyboard did not go")

        // A turn of 1,800 rounds, 200 ms apart, six minutes: at the end, following each as it comes.
        app.buttons["Send"].tap()
        for _ in 0..<2 {
            sleep(1)
            XCTAssertTrue(Self.aRoundInView(transcript), "the end of the transcript is out of view")
            XCTAssertTrue(Self.workingLineInView(transcript), "the working line at the end of the transcript is out of view")
            XCTAssertFalse(pill.exists, "the transcript left its end as rounds came")
        }

        // A little up, where the end took the owner back, then further: the rounds that
        // come leave the reader where they were.
        let scrolls: [(String, () -> Void)] = [
            ("a little up", {
                // A loaded simulator can take seconds to deliver the drag while rounds stream, and
                // it then moves nothing: the view stays at the end and rightly follows it. Up to
                // three drags, until the arrow shows the reader left the end; a transcript that
                // takes them back to it shows no arrow after all three.
                let start = transcript.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.4))
                for _ in 0..<3 where !pill.exists {
                    start.press(forDuration: 0.05, thenDragTo: start.withOffset(CGVector(dx: 0, dy: 80)),
                                withVelocity: .slow, thenHoldForDuration: 0.3)
                    _ = pill.waitForExistence(timeout: 5)
                }
            }),
            // Two flings: six took a loaded simulator over a minute. A turn that ends before the
            // arrow is tapped folds its rounds from under the reader, who is then at the end,
            // without an arrow.
            ("further up", { for _ in 0..<2 { transcript.swipeDown(velocity: .fast) } }),
        ]
        for (shape, scroll) in scrolls {
            scroll()
            // Where the reader's own scroll comes to rest: a fling was still settling
            // a second after it, 21 points from where it came to rest.
            guard let (text, frame) = Self.settledTextInView(transcript) else {
                XCTFail("\(shape): nothing to read after scrolling up")
                continue
            }
            XCTAssertTrue(pill.waitForExistence(timeout: 5), "\(shape): no arrow to the end while scrolled up")
            sleep(2)
            // From a snapshot, as the text was found: asked for by its value, a row that had left
            // the view failed the query itself ("Failed to get matching snapshot"), not the check.
            let now = Self.frame(of: text, in: transcript)
            XCTAssertNotNil(now, "\(shape): what the reader read left the view")
            if let now {
                XCTAssertEqual(now.minY, frame.minY, accuracy: 1, "\(shape): the transcript moved under the reader")
            }
        }

        // The pill goes back to the end, which follows again.
        pill.tap()
        XCTAssertTrue(pill.waitForNonExistence(timeout: 5))
        sleep(1)
        XCTAssertTrue(Self.aRoundInView(transcript), "the arrow took the reader to a blank end")
        XCTAssertTrue(Self.workingLineInView(transcript), "the arrow did not take the reader to the end")
        XCTAssertFalse(pill.exists, "the transcript left its end again")
    }

    /// A hard fling up a long session reached the first row laid out and stayed at the top as
    /// more came in above, page after page: the next one was at the session's start.
    @MainActor
    func testAHardFlingUpALongSessionGoesAsFarAsItWasFlung() throws {
        let environment = ProcessInfo.processInfo.environment
        guard let link = environment["HERDER_LONG_LINK"], let passkey = environment["HERDER_LONG_PASSKEY"],
              !link.isEmpty, !passkey.isEmpty else {
            throw XCTSkip("needs HERDER_LONG_LINK and HERDER_LONG_PASSKEY")
        }
        let app = XCUIApplication()
        app.launchEnvironment["HERDER_PROFILE"] = "transcript-fling-\(UUID().uuidString)"
        app.launchEnvironment["HERDER_FAKE_FLEET"] = link
        app.launchEnvironment["HERDER_FAKE_PASSKEY"] = passkey
        app.launch()
        let session = app.buttons.matching(NSPredicate(format: "label CONTAINS 'A long transcript,'")).firstMatch
        XCTAssertTrue(session.waitForExistence(timeout: 30))
        session.tap()
        let transcript = app.descendants(matching: .any)["transcript"].firstMatch
        XCTAssertTrue(transcript.waitForExistence(timeout: 10))
        XCTAssertTrue(Self.drawn(transcript, within: 10))
        sleep(2)

        // A fling at 8,000 points a second goes some 4,200. With the fault the second or third
        // went past 15,000; ended as the rows came in, the second went 2,600.
        var before = try Self.belowView(transcript)
        for fling in 1...3 {
            transcript.swipeDown(velocity: XCUIGestureVelocity(rawValue: 8000))
            // Until it holds still: a fling takes over three seconds, and one on its way adds to the next.
            var now = try Self.belowView(transcript)
            for _ in 0..<20 {
                sleep(1)
                let last = now
                now = try Self.belowView(transcript)
                if abs(now - last) < 1 { break }
            }
            print("RESULT fling \(fling) moved \(now - before)")
            XCTAssertGreaterThan(now - before, 3500, "fling \(fling) stopped short")
            XCTAssertLessThan(now - before, 7000, "fling \(fling) went past what it was flung")
            before = now
        }
    }

    /// How far the transcript goes on below the view, by the last text laid out.
    @MainActor
    private static func belowView(_ transcript: XCUIElement) throws -> CGFloat {
        let snapshot = try transcript.snapshot()
        let end = try XCTUnwrap(shown(in: snapshot).map(\.frame.maxY).max(), "nothing laid out")
        return end - snapshot.frame.maxY
    }

    /// The owner's iPhone showed a long coordinator of tall reports blank from its header to its
    /// composer, with only the arrow to the end. Its machine is on a slow link, as their phone
    /// was: opened, it shows the latest events while its history comes. Read up while it does,
    /// up to its start a swipe at a time and back down, and taken to its end by the arrow, it
    /// shows rows at every step.
    @MainActor
    func testALongCoordinatorOfTallReportsStaysDrawn() throws {
        let environment = ProcessInfo.processInfo.environment
        guard let link = environment["HERDER_LONG_LINK"], let passkey = environment["HERDER_LONG_PASSKEY"],
              !link.isEmpty, !passkey.isEmpty else {
            throw XCTSkip("needs HERDER_LONG_LINK and HERDER_LONG_PASSKEY")
        }
        let app = XCUIApplication()
        app.launchEnvironment["HERDER_PROFILE"] = "transcript-coordinator-\(UUID().uuidString)"
        app.launchEnvironment["HERDER_FAKE_FLEET"] = link
        app.launchEnvironment["HERDER_FAKE_PASSKEY"] = passkey
        app.launch()
        XCTAssertTrue(app.tabBars.buttons["Sessions"].waitForExistence(timeout: 30))
        let session = app.buttons.matching(NSPredicate(format: "label CONTAINS 'A long coordinator,'")).firstMatch
        XCTAssertTrue(session.waitForExistence(timeout: 30))
        session.tap()
        let transcript = app.descendants(matching: .any)["transcript"].firstMatch
        XCTAssertTrue(app.descendants(matching: .any)["composer"].firstMatch.waitForExistence(timeout: 10))
        // Its history comes in as it opens: the reports, then the turns before them.
        XCTAssertTrue(Self.drawn(transcript, within: 30), "blank as it opened")
        var blanks: [String] = []
        func check(_ step: String) {
            guard !Self.drawn(transcript, within: 3) else { return }
            blanks.append(step)
            let shot = XCTAttachment(screenshot: app.screenshot())
            shot.name = "blank \(step)"
            shot.lifetime = .keepAlways
            add(shot)
        }
        // Up the latest events, as the history comes in above them.
        for swipe in 0..<2 {
            transcript.swipeDown(velocity: .slow)
            check("up the latest events, \(swipe + 1)")
        }
        // Kept, to tell from the run that the history came over the slow link after this.
        let up = XCTAttachment(screenshot: app.screenshot())
        up.name = "up the latest events"
        up.lifetime = .keepAlways
        add(up)
        for wait in 0..<30 {
            Thread.sleep(forTimeInterval: 1.5)
            check("as the history came, \(wait)")
        }
        for swipe in 0..<12 {
            transcript.swipeDown(velocity: .fast)
            check("swiping up, \(swipe + 1)")
        }
        for swipe in 0..<12 {
            transcript.swipeUp(velocity: .fast)
            check("swiping down, \(swipe + 1)")
        }
        let pill = app.buttons["transcript-new"]
        if pill.exists {
            pill.tap()
            check("at the end by the arrow")
        }
        XCTAssertEqual(blanks, [], "the transcript showed no rows: \(blanks.joined(separator: "; "))")
    }

    /// Whether `transcript` shows a text, within `seconds`: from one snapshot of it at a time.
    /// Blank, it showed none, only the arrow to the end over it.
    @MainActor
    private static func drawn(_ transcript: XCUIElement, within seconds: TimeInterval) -> Bool {
        let deadline = Date().addingTimeInterval(seconds)
        repeat {
            if let snapshot = try? transcript.snapshot() {
                let view = snapshot.frame
                if shown(in: snapshot).contains(where: { $0.frame.maxY > view.minY + 1 && $0.frame.minY < view.maxY - 1 }) {
                    return true
                }
            }
            Thread.sleep(forTimeInterval: 0.2)
        } while Date() < deadline
        return false
    }

    /// The texts in `snapshot`, of a row's text views and labels.
    private static func shown(in snapshot: XCUIElementSnapshot) -> [XCUIElementSnapshot] {
        let text = [.textView, .staticText].contains(snapshot.elementType) && snapshot.frame.height > 0
        return (text ? [snapshot] : []) + snapshot.children.flatMap { shown(in: $0) }
    }

    /// Whether a round shows in `transcript`, within ten seconds: from one snapshot of it at a
    /// time. A round comes every 200 ms and takes the one before up out of view; the rounds
    /// asked for one by one, near a second apiece on the simulator, were each answered for
    /// another moment, and those in view had left it by the time they were asked.
    @MainActor
    private static func aRoundInView(_ transcript: XCUIElement) -> Bool {
        let deadline = Date().addingTimeInterval(10)
        // Three looks however long they take: on a loaded simulator one took 17 seconds, as rounds
        // came and went, and found none though the newest was on screen.
        var looks = 0
        repeat {
            looks += 1
            if let snapshot = try? transcript.snapshot() {
                let view = snapshot.frame
                if rounds(in: snapshot).contains(where: { $0.frame.maxY > view.minY && $0.frame.minY < view.maxY }) {
                    return true
                }
            }
            Thread.sleep(forTimeInterval: 0.1)
        } while Date() < deadline || looks < 3
        return false
    }

    /// The working line stays below the streaming rounds. On a loaded simulator the snapshot
    /// can miss the round text views as they are replaced, even with the latest round on screen.
    @MainActor
    private static func workingLineInView(_ transcript: XCUIElement) -> Bool {
        let deadline = Date().addingTimeInterval(25)
        repeat {
            if let snapshot = try? transcript.snapshot() {
                let view = snapshot.frame
                if shown(in: snapshot).contains(where: {
                    $0.label == "Working…" && $0.frame.maxY > view.minY && $0.frame.minY < view.maxY
                }) {
                    return true
                }
            }
            Thread.sleep(forTimeInterval: 0.1)
        } while Date() < deadline
        return false
    }

    /// The text of a block in view in `transcript`, a round's if one shows, and where it is:
    /// from one snapshot of it. Asked block by block whether it was hittable, near a second
    /// apiece on a loaded simulator, the rounds took longer than the turn streams: it ended and
    /// folded them away, and there was nothing left to read.
    @MainActor
    private static func textInView(_ transcript: XCUIElement) -> (String, CGRect)? {
        guard let snapshot = try? transcript.snapshot() else { return nil }
        let view = snapshot.frame
        let shown = texts(in: snapshot).filter { $0.frame.maxY > view.minY && $0.frame.minY < view.maxY }
            .compactMap { block in (block.value as? String).map { ($0, block.frame) } }
            .filter { !$0.0.isEmpty }
        return shown.first { $0.0.hasPrefix("Round ") } ?? shown.first
    }

    /// A text in view once it has held still for a second, up to ten seconds: where the reader's
    /// scroll came to rest. Still moving after ten, where it is then; the check after tells.
    @MainActor
    private static func settledTextInView(_ transcript: XCUIElement) -> (String, CGRect)? {
        sleep(1)
        guard var (text, frame) = textInView(transcript) else { return nil }
        var still = 0
        for _ in 0..<20 where still < 2 {
            usleep(500_000)
            guard let now = Self.frame(of: text, in: transcript) else {
                guard let found = textInView(transcript) else { return nil }
                (text, frame, still) = (found.0, found.1, 0)
                continue
            }
            still = abs(now.minY - frame.minY) < 0.5 ? still + 1 : 0
            frame = now
        }
        return (text, frame)
    }

    /// Where the block reading `text` is in `transcript`, from one snapshot of it; `nil` if it
    /// is not in view.
    @MainActor
    private static func frame(of text: String, in transcript: XCUIElement) -> CGRect? {
        guard let snapshot = try? transcript.snapshot() else { return nil }
        let view = snapshot.frame
        return texts(in: snapshot).first { $0.value as? String == text }
            .map(\.frame)
            .flatMap { $0.maxY > view.minY && $0.minY < view.maxY ? $0 : nil }
    }

    /// The text views in `snapshot`.
    private static func texts(in snapshot: XCUIElementSnapshot) -> [XCUIElementSnapshot] {
        (snapshot.elementType == .textView ? [snapshot] : []) + snapshot.children.flatMap { texts(in: $0) }
    }

    /// The rounds of work in `snapshot`.
    private static func rounds(in snapshot: XCUIElementSnapshot) -> [XCUIElementSnapshot] {
        let round = snapshot.elementType == .textView && (snapshot.value as? String)?.hasPrefix("Round ") == true
        return (round ? [snapshot] : []) + snapshot.children.flatMap { rounds(in: $0) }
    }
}
