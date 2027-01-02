import Foundation
import Herder
import Testing
import WatchLink
@testable import HerderKit

/// What the iPhone answers the watch, which asks while the iPhone app is in the background and
/// its client sleeps.
@MainActor
struct WatchAnswersTests {
    @Test(.enabled(if: FakeDaemon.path != nil, "needs HERDER_FAKE_DAEMON"))
    func aReplyFromTheWatchWakesTheSleepingClientAndLands() async throws {
        let daemon = try FakeDaemon()
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            Issue.record("cannot open a fresh profile")
            return
        }
        let following = Task { await fleet.follow() }
        defer { following.cancel() }
        let machine = try await fleet.signIn(to: daemon)
        try await fleet.client.synced(hostId: machine.hostId)
        let key = try await fleet.createSession(
            on: machine.hostId, repo: daemon.repo, projectId: nil, accountId: daemon.account, model: "",
            mode: .fullAccess, prompt: "Hello")
        #expect(await eventually { fleet.sessions[key]?.status == .idle && fleet.sessions[key]?.turn == nil })

        // The iPhone app went to the background.
        fleet.suspend()
        let id = WatchView.id(key)
        #expect(await WatchAnswers.send("From the watch", to: id, in: fleet, within: .seconds(60)) == .ok)
        #expect(await eventually {
            fleet.session(key)?.log.contains { entry in
                guard case .item(let item) = entry, case .userMessage(let text, _, _) = item.body else { return false }
                return text == "From the watch"
            } == true
        })
        // And the list it asks for after comes from a machine it reaches.
        fleet.suspend()
        #expect(await WatchAnswers.reaches(fleet, within: .seconds(60)))
        #expect(WatchView.sessions(fleet.lists.all).contains { $0.id == id })
    }

    @Test func aSessionTheWatchNamesWrongIsRefusedInWords() async throws {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            Issue.record("cannot open a fresh profile")
            return
        }
        #expect(await WatchAnswers.send("Hi", to: "no-slash", in: fleet) == .failed("This session is gone."))
    }
}
