import Foundation
import Herder
@testable import HerderKit
import Observation
import Testing

/// Sending from a draft does not hold the draft open: the fleet starts the session in the
/// background, listed as starting until its machine creates it.
@MainActor
struct DraftStartTests {
    let drafts = PromptDrafts(directory: FileManager.default.temporaryDirectory
        .appendingPathComponent("drafts-\(UUID().uuidString)", isDirectory: true))

    @Test(.enabled(if: FakeDaemon.path != nil, "needs HERDER_FAKE_DAEMON"))
    func aSentDraftStartsInTheBackground() async throws {
        let daemon = try FakeDaemon()
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            Issue.record("cannot open a fresh profile")
            return
        }
        let following = Task { await fleet.follow() }
        defer { following.cancel() }
        let machine = try await fleet.signIn(to: daemon)
        try await fleet.client.synced(hostId: machine.hostId)
        let draft = Draft(hostId: machine.hostId, repo: daemon.repo)

        let sent = fleet.start(draft, accountId: daemon.account, model: "", mode: .ask, prompt: "Say hello.",
                               drafts: drafts)
        // Listed at once, before the machine answers, so the draft can close.
        #expect(fleet.starting.map(\.prompt) == ["Say hello."])
        #expect(fleet.starting.first?.draft == draft)
        // Held on disk meanwhile, so quitting now loses nothing, and not listed as waiting too.
        #expect(PromptDrafts(directory: drafts.directory).sent.map(\.text) == ["Say hello."])
        #expect(fleet.awaited(in: drafts).isEmpty)
        fleet.settlePlacements(in: drafts)
        #expect(drafts.sent.count == 1)
        // Still held as its session is created, which is before the machine has the prompt.
        let held = HeldCount()
        withObservationTracking { _ = fleet.starting } onChange: {
            MainActor.assumeIsolated { held.atCreation = drafts.sent.count }
        }

        let key = try await sent.value.get()
        #expect(fleet.starting.isEmpty)
        #expect(await eventually {
            fleet.lists.projects.flatMap(\.sessions).contains { $0.key == key && $0.activity == "Hello, world." }
        })
        #expect(fleet.toast == nil)
        #expect(drafts.load(draft.key) == nil)
        #expect(held.atCreation == 1)
        #expect(PromptDrafts(directory: drafts.directory).sent.isEmpty)
    }

    @MainActor private final class HeldCount {
        var atCreation: Int?
    }

    @Test(.enabled(if: FakeDaemon.path != nil, "needs HERDER_FAKE_DAEMON"))
    func aStartThatFailsPutsThePromptBackAndSaysSo() async throws {
        let daemon = try FakeDaemon()
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            Issue.record("cannot open a fresh profile")
            return
        }
        let following = Task { await fleet.follow() }
        defer { following.cancel() }
        let machine = try await fleet.signIn(to: daemon)
        try await fleet.client.synced(hostId: machine.hostId)
        let draft = Draft(hostId: machine.hostId, repo: daemon.repo)
        // Written in the draft while the first prompt was starting.
        drafts.save(.init(text: "And another thing.", images: [], draft: draft), for: draft.key)
        let other = Draft(hostId: machine.hostId, repo: daemon.repo)
        drafts.save(.init(text: "Another session.", images: [], draft: other), for: other.key)

        let sent = fleet.start(draft, accountId: "no-such-account", model: "", mode: .ask, prompt: "Say hello.",
                               drafts: drafts)
        #expect(fleet.starting.count == 1)
        guard case .failure = await sent.value else {
            Issue.record("started a session on an account the machine does not have")
            return
        }
        #expect(fleet.starting.isEmpty)
        #expect(drafts.load(draft.key)?.text == "Say hello.\n\nAnd another thing.")
        #expect(drafts.load(other.key)?.text == "Another session.")
        #expect(drafts.unsent.map(\.draft) == [other, draft])
        let toast = try #require(fleet.toast)
        #expect(toast.failed)
        #expect(toast.text == "Could not start the session on \(machine.name)")
    }
}
