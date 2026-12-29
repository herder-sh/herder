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

    /// A first prompt its machine refused stays on disk, also refused again, until the session's
    /// journal shows it arrived.
    @Test func aRefusedFirstPromptIsKeptUntilTheMachineHasIt() async throws {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            throw CancellationError()
        }
        fleet.setMachinesForTesting([machine("studio", name: "studio", sessions: ["01A"])])
        var script = Script("01A", host: "studio")
        fleet.applyForTesting(SessionUpdate(events: [script.event(created())], streaming: []), to: script.key)
        let held = drafts.hold(.init(text: "Say hello.", images: []), from: Draft(hostId: "studio"), for: "studio")
        // No profile knows this machine, so the client refuses to send to it.
        await fleet.submit("Say hello.", to: script.key)
        fleet.started(script.key, from: held, in: drafts)
        #expect(drafts.sent.isEmpty)
        func onDisk() -> [String] { PromptDrafts(directory: drafts.directory).sent.map(\.text) }
        #expect(onDisk() == ["Say hello."])
        let refused = try #require(fleet.session(script.key)?.outbox.first)
        #expect(!refused.pending)
        await fleet.resubmit(refused, to: script.key)
        #expect(onDisk() == ["Say hello."])
        let sent = try #require(fleet.session(script.key)?.outbox.first)
        var arrived = script.event(.itemAdded(item: Item(agentMessage: nil, parentCallId: nil, id: "u", turnId: "t1",
                                                         body: .userMessage(text: "Say hello.", attachments: []))))
        arrived.seq = max(arrived.seq, sent.after + 1)
        fleet.applyForTesting(SessionUpdate(events: [arrived], streaming: []), to: script.key)
        #expect(fleet.session(script.key)?.outbox.isEmpty == true)
        #expect(onDisk().isEmpty)
    }

    /// Its session going from its machine's list and coming back says nothing of the prompt: it
    /// stays on disk, and the next launch puts it back in its draft.
    @Test func aRefusedFirstPromptOutlivesItsSession() async throws {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            throw CancellationError()
        }
        let listed = machine("studio", name: "studio", sessions: ["01A"])
        fleet.update([listed])
        var script = Script("01A", host: "studio")
        fleet.applyForTesting(SessionUpdate(events: [script.event(created())], streaming: []), to: script.key)
        let draft = Draft(hostId: "studio")
        let held = drafts.hold(.init(text: "Say hello.", images: []), from: draft, for: "studio")
        await fleet.submit("Say hello.", to: script.key)
        fleet.started(script.key, from: held, in: drafts)
        fleet.update([machine("studio", name: "studio", sessions: [])])
        #expect(fleet.session(script.key) == nil)
        fleet.update([listed])
        fleet.applyForTesting(SessionUpdate(events: [script.event(created())], streaming: []), to: script.key)
        #expect(fleet.session(script.key)?.outbox.isEmpty == true)

        let reopened = PromptDrafts(directory: drafts.directory)
        #expect(reopened.sent.map(\.text) == ["Say hello."])
        fleet.settlePlacements(in: reopened)
        #expect(reopened.load(draft.key)?.text == "Say hello.")
        #expect(PromptDrafts(directory: drafts.directory).unsent.map(\.draft) == [draft])
    }

    /// What the machine answered tells, not the session, which may go while the prompt is on its way.
    @Test func aFirstPromptIsJudgedByItsAnswerWhenItsSessionIsGone() async throws {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            throw CancellationError()
        }
        let gone = machine("studio", name: "studio", sessions: [])
        let key = SessionKey(hostId: "studio", sessionId: "01A")
        func onDisk() -> [String] { PromptDrafts(directory: drafts.directory).sent.map(\.text) }
        fleet.update([gone])
        let taken = drafts.hold(.init(text: "Taken.", images: []), from: Draft(hostId: "studio"), for: "studio")
        fleet.started(key, from: taken, in: drafts)
        #expect(onDisk().isEmpty)

        let refused = drafts.hold(.init(text: "Refused.", images: []), from: Draft(hostId: "studio"), for: "studio")
        // No profile knows this machine, so the client refuses to send to it. The session comes
        // back before `started`, without what was sent.
        await fleet.send(.sendPrompt(sessionId: "01A", text: "Refused.", images: [], files: []), about: key)
        var script = Script("01A", host: "studio")
        fleet.applyForTesting(SessionUpdate(events: [script.event(created())], streaming: []), to: key)
        fleet.started(key, from: refused, in: drafts)
        fleet.applyForTesting(SessionUpdate(events: [], streaming: []), to: key)
        #expect(onDisk() == ["Refused."])
    }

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
