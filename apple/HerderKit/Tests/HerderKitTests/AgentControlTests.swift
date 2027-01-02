import AgentActivity
import AVFoundation
import Foundation
import Herder
@testable import HerderKit
import Testing

/// An iPhone that is locked: a microphone that hears `words` for as long as the test lets it, and
/// what its Live Activity showed.
@MainActor private final class LockedPhone: AgentControlPhone {
    struct Refused: Error {}
    enum Step: Equatable { case session, activity, microphone, closed }

    var showsActivities = true
    var refusesSession = false, refusesActivity = false, refusesMicrophone = false
    private(set) var records = false
    /// What it was asked to open, in order.
    private(set) var steps: [Step] = []
    /// Every state the Live Activity showed, the last one it ended with too.
    private(set) var shown: [AgentActivityState] = []
    private(set) var ended: AgentActivityState?
    /// iOS's time for herder in the background is over.
    private(set) var over: (@MainActor () -> Void)?
    private(set) var asleep = false, awake = false
    private(set) var link: URL?
    /// A call takes the microphone.
    private(set) var interrupts: () -> Void = {}
    /// How loud each tenth of a second is: speech, or 0 for none.
    var level: Float = 0.1

    func start(quits: @escaping @MainActor () -> Void) {}
    func openSession() throws {
        records = false
        if refusesSession { throw Refused() }
        steps.append(.session)
    }
    func closeSession() { steps.append(.closed) }
    func record(_ audio: Dictation.Samples.Continuation) throws -> (() -> Void) {
        if refusesMicrophone { throw HerderError.Local(detail: "The microphone could not start.") }
        steps.append(.microphone)
        records = true
        // Half a second at once: less than a quarter counts as no speech.
        audio.yield(Array(repeating: level, count: 8_000))
        let feeding = Task {
            while !Task.isCancelled {
                audio.yield(Array(repeating: level, count: 1_600))
                try? await Task.sleep(for: .milliseconds(100))
            }
        }
        interrupts = {
            feeding.cancel()
            audio.finish()
        }
        return { feeding.cancel() }
    }
    func show(_ state: AgentActivityState, name: String, link: URL?) throws {
        if refusesActivity { throw Refused() }
        steps.append(.activity)
        shown.append(state)
        self.link = link
        ended = nil
    }
    func update(_ state: AgentActivityState) { shown.append(state) }
    func end(_ state: AgentActivityState) {
        shown.append(state)
        ended = state
    }
    func stayAwake(_ over: @escaping @MainActor () -> Void) {
        self.over = over
        awake = true
    }
    func sleep(_ fleet: Fleet?) {
        asleep = true
        awake = false
    }
}

/// A speech model that takes its time while the test says so: to load, or to write down words.
@MainActor private final class Model {
    var loading = false, writing = false
    func loads() async { while loading { try? await Task.sleep(for: .milliseconds(20)) } }
    func writes(_ words: String) async -> String {
        while writing { await Task.detached { try? await Task.sleep(for: .milliseconds(20)) }.value }
        return words
    }
}

/// The person's made-up agent, and the control that talks to it.
@MainActor private final class Control {
    let fleet: Fleet
    let phone = LockedPhone()
    let control: AgentControl
    let model = Model()
    let drafts = PromptDrafts(directory: temporaryProfile())
    private(set) var sent: [CommandBody] = []
    var refusal: (any Error)?
    /// Its machine is out of reach, or the connection goes before it has answered.
    var offline = false
    /// The messages, by number, that the connection goes from.
    var stalled: Set<Int> = []
    private var messages = 0

    private func connects() async -> Bool {
        while offline, (try? await Task.sleep(for: .milliseconds(20))) != nil {}
        return !offline
    }
    /// As the client does, it holds the message whatever becomes of who sent it.
    private func held() async {
        messages += 1
        let number = messages
        while stalled.contains(number) { await Task.detached { try? await Task.sleep(for: .milliseconds(20)) }.value }
    }

    init(_ words: String, fleet: Fleet, undo: Duration = .milliseconds(300), sends: Bool = true,
         access: AVAuthorizationStatus = .authorized) {
        self.fleet = fleet
        let phone = phone, model = model
        control = AgentControl(phone: phone, dictation: Dictation(
            prepare: { await model.loads() }, capture: { try phone.record($0) },
            decode: { _, _ in await model.writes(words) }, authorize: { .granted }), undoTime: undo)
        control.voice.fleet = fleet
        control.voice.drafts = drafts
        control.voice.microphone = AgentVoice.Microphone(status: { access }, ask: {})
        control.voice.stopComposer = { false }
        control.voice.sendsOutside = { sends }
        // The client of a made-up fleet knows of no machine, and would empty it.
        control.wake = { _ in }
        control.reaches = { [weak self] _, _ in await self?.connects() ?? false }
        control.deliver = { [weak self] _, command, _ in
            await self?.held()
            if let refusal = self?.refusal { throw refusal }
            self?.sent.append(command)
        }
    }

    var kept: String? { drafts.load(PromptDrafts.agentKey)?.text }
    var prompts: [String] {
        sent.compactMap { if case .sendPrompt(_, let text, _, _, _) = $0 { text } else { nil } }
    }

    private var script = {
        var script = Script(AgentSample.agent.sessionId, host: AgentSample.agent.hostId)
        // After all it did before.
        for _ in 0..<20 { _ = script.event(AgentScript.created) }
        return script
    }()
    /// The agent's turn `turn` ends with `answer` to `prompt`.
    func agentAnswers(_ prompt: String, turn: String = "t9",
                      _ answer: String = "It is merged.\n\nThe button works on every screen now.") {
        let bodies = AgentScript.turn(turn, [AgentScript.asks(turn, prompt)], [AgentScript.says(turn, answer)])
        fleet.applyForTesting(SessionUpdate(events: bodies.map { script.event($0) }, streaming: []), to: AgentSample.agent)
    }

    func reaches(_ state: AgentVoice.State) async -> Bool { await eventually { control.voice.state == state } }
    func ends() async -> AgentActivityState? {
        _ = await eventually { phone.ended != nil }
        return phone.ended
    }
}

/// In `DictationTests`, whose tests run one at a time: one dictation at a time runs in the app.
extension DictationTests {
    @MainActor @Suite(.serialized) struct AgentControlTests {
        /// The second press ends the recording; what was said goes once, as a message that says
        /// where it was spoken.
        @Test func aSecondPressSendsOnce() async throws {
            let test = Control("How is the release going?", fleet: try AgentSample.fleet())
            try await test.control.press()
            #expect(test.control.voice.state == .listening)
            try await test.control.press()
            #expect(await eventually { !test.sent.isEmpty })
            // It could be taken back first, however short that is here.
            #expect(test.phone.shown.contains(AgentControl.shown(.sent(answered: false), voice: test.control.voice, name: "Juniper")))
            try await Task.sleep(for: .milliseconds(600))
            #expect(test.prompts == ["How is the release going?\n\n(Spoken to herder’s control on the iPhone, which works while it is locked)"])
            #expect(test.sent.count == 1)
            #expect(test.kept == nil)
        }

        /// With nobody to press anything, silence after speech ends it.
        @Test func silenceSends() async throws {
            let test = Control("Merge it.", fleet: try AgentSample.fleet())
            try await test.control.press()
            try await Task.sleep(for: .seconds(1))
            #expect(test.control.voice.state == .listening)
            test.phone.level = 0
            #expect(await eventually { test.prompts.count == 1 })
        }

        /// A press in the two seconds takes it back: a locked iPhone's Live Activity has no button
        /// that works.
        @Test func aPressTakesBack() async throws {
            let test = Control("Delete the old branch.", fleet: try AgentSample.fleet(), undo: .seconds(600))
            try await test.control.press()
            try await test.control.press()
            #expect(await test.reaches(.sent(answered: false)))
            #expect(test.phone.shown.last == AgentActivityState(.working, "Sent to Juniper", hint: "Press the control again to take it back.", action: .undo))
            try await test.control.press()
            #expect(await test.ends()?.title == "Taken back. Nothing was sent.")
            #expect(!test.control.busy)
            try await Task.sleep(for: .milliseconds(500))
            #expect(test.sent.isEmpty)
            #expect(test.kept == nil)
        }

        /// iOS stops a recording that no Live Activity shows, and refuses a session once one has
        /// begun: the session, the activity, then the microphone.
        @Test func opensInTheOrderIOSWants() async throws {
            let test = Control("Hello.", fleet: try AgentSample.fleet())
            try await test.control.press()
            #expect(test.phone.steps == [.session, .activity, .microphone])
            #expect(test.phone.shown.first == AgentActivityState(
                .listening, "Listening", text: "Say it…", hint: "Ends when you stop talking.", action: .send))
            #expect(test.phone.link.flatMap(AppLink.init) == .session(AgentSample.agent))
            test.control.voice.cancel()
        }

        /// Where it cannot record it says so, for the app to open; nothing records or shows.
        @Test func whatItCannotDoOpensTheApp() async throws {
            func refused(_ need: AgentControl.NeedsApp, access: AVAuthorizationStatus = .authorized,
                         _ change: (LockedPhone) -> Void) async throws {
                let test = Control("Hello.", fleet: try AgentSample.fleet(), access: access)
                change(test.phone)
                await #expect(throws: need) { try await test.control.press() }
                #expect(!test.phone.records)
                #expect(test.sent.isEmpty)
            }
            for access in [AVAuthorizationStatus.notDetermined, .denied] { try await refused(.microphone, access: access) { _ in } }
            try await refused(.activity) { $0.showsActivities = false }
            try await refused(.activity) { $0.refusesActivity = true }
            try await refused(.audio) { $0.refusesSession = true }
            try await refused(.audio) { $0.refusesMicrophone = true }
            await #expect(throws: AgentControl.NeedsApp.profile) { try await AgentControl(phone: LockedPhone()).press() }
        }

        /// Whoever holds the locked iPhone answers no question of the agent's, whatever they say,
        /// and no approval: it is a message.
        @Test func neverAnswersAQuestionOrAnApproval() async throws {
            for request in [AgentSample.question(), AgentSample.approval] {
                for words in ["Publish", "Yes, allow it."] {
                    let test = Control(words, fleet: try AgentSample.fleet(AgentSample.waits([request])))
                    try await test.control.press()
                    #expect(test.control.voice.question == nil)
                    try await test.control.press()
                    #expect(await eventually { !test.sent.isEmpty })
                    #expect(test.prompts == [AgentVoice.spokenOutside(words)])
                    #expect(test.sent.count == 1)
                    // Nor does the Lock Screen show what was asked.
                    #expect(!test.phone.shown.contains { "\($0)".contains("release") })
                }
            }
        }

        /// With the setting off, words are recorded and wait in the chat.
        @Test func keepsWordsWhenItDoesNotSend() async throws {
            let test = Control("Merge it.", fleet: try AgentSample.fleet(), sends: false)
            try await test.control.press()
            try await test.control.press()
            #expect(await test.ends()?.title == "Kept in the chat. Nothing was sent.")
            #expect(test.kept == "Merge it.")
            try await Task.sleep(for: .milliseconds(600))
            #expect(test.sent.isEmpty)
        }

        /// Words the agent's machine does not take are in the chat, and the Lock Screen says so.
        @Test func keepsWordsThatDoNotArrive() async throws {
            let test = Control("Merge it.", fleet: try AgentSample.fleet())
            test.refusal = HerderError.Local(detail: "out of reach")
            try await test.control.press()
            try await test.control.press()
            #expect(await test.ends() == AgentActivityState(.failed, "Not sent. Your words are kept in the chat."))
            #expect(test.kept == "Merge it.")
            #expect(test.phone.asleep)
        }

        /// iOS puts herder to sleep before the words went: they are in the chat, and never go.
        @Test func keepsWordsWhenTimeRunsOut() async throws {
            let test = Control("Merge it.", fleet: try AgentSample.fleet(), undo: .seconds(600))
            try await test.control.press()
            try await test.control.press()
            #expect(await test.reaches(.sent(answered: false)))
            test.phone.over?()
            #expect(test.phone.ended == AgentActivityState(.failed, "Not sent. Your words are kept in the chat."))
            #expect(test.kept == "Merge it.")
            #expect(!test.control.busy)
            try await Task.sleep(for: .milliseconds(500))
            #expect(test.sent.isEmpty)
        }

        /// iOS puts herder to sleep while it still waits for the machine: a connection that comes
        /// back later sends nothing that the Lock Screen called unsent.
        @Test func sendsNothingLaterThatItCalledUnsent() async throws {
            let test = Control("Merge it.", fleet: try AgentSample.fleet())
            test.offline = true
            try await test.control.press()
            try await test.control.press()
            #expect(await eventually { test.control.voice.pending && test.control.voice.state == .idle })
            test.phone.over?()
            #expect(test.phone.ended == AgentActivityState(.failed, "Not sent. Your words are kept in the chat."))
            #expect(test.kept == "Merge it.")
            test.offline = false
            try await Task.sleep(for: .milliseconds(500))
            #expect(test.sent.isEmpty)
        }

        /// Handed to the client, which holds them through a lost connection, they may still go: it
        /// says so, and does not call them unsent.
        @Test func saysWhenItCannotTellWhetherItWasSent() async throws {
            let test = Control("Merge it.", fleet: try AgentSample.fleet())
            test.stalled = [1]
            try await test.control.press()
            try await test.control.press()
            #expect(await eventually { test.control.voice.pending && test.control.voice.state == .idle })
            try await Task.sleep(for: .milliseconds(200))
            test.phone.over?()
            #expect(test.phone.ended == AgentControl.unsure(name: "Juniper"))
            #expect(test.kept == "Merge it.")
            // They went after all: the draft no longer has them.
            test.stalled = []
            #expect(await eventually { test.kept == nil })
            #expect(test.prompts == [AgentVoice.spokenOutside("Merge it.")])
        }

        /// herder can be ended without being told while the words are on their way: they are in the
        /// chat's draft until they have arrived.
        @Test func wordsOnTheirWayAreInTheDraft() async throws {
            let test = Control("Merge it.", fleet: try AgentSample.fleet())
            test.stalled = [1]
            try await test.control.press()
            try await test.control.press()
            #expect(await eventually { test.control.voice.pending && test.control.voice.state == .idle })
            #expect(test.kept == "Merge it.")
            test.stalled = []
            #expect(await test.ends() == AgentControl.arrived(name: "Juniper"))
            #expect(test.kept == nil)
        }

        /// With herder on the screen its chat does not have the words that are on their way, which the
        /// person would send again; what is typed meanwhile stays.
        @Test func wordsOnTheirWayAreNotInTheOpenChat() async throws {
            let test = Control("Merge it.", fleet: try AgentSample.fleet())
            var composer = ""
            test.drafts.composer(UUID(), of: PromptDrafts.agentKey) { words, instead, _ in composer = PromptDrafts.putting(words, to: composer, instead: instead) }
            test.stalled = [1]
            try await test.control.press()
            try await test.control.press()
            #expect(await eventually { test.control.voice.pending && test.control.voice.state == .idle })
            #expect(composer == "Merge it.")
            test.control.voice.screen(shows: true)
            #expect(composer.isEmpty && test.kept == nil)
            // Left again, herder can be ended.
            test.control.voice.screen(shows: false)
            #expect(composer == "Merge it." && test.kept == "Merge it.")
            test.control.voice.screen(shows: true)
            test.drafts.append("And then rest.", to: PromptDrafts.agentKey)
            test.stalled = []
            #expect(await test.ends() == AgentControl.arrived(name: "Juniper"))
            #expect(composer == "And then rest." && test.kept == "And then rest.")
            #expect(test.sent.count == 1)
        }

        /// Said with herder on the screen, as from Control Centre over it, words that do not go are
        /// in the chat all the same.
        @Test func wordsThatDoNotGoAreInTheOpenChat() async throws {
            let test = Control("Merge it.", fleet: try AgentSample.fleet())
            test.control.voice.screen(shows: true)
            test.stalled = [1]
            test.refusal = HerderError.Local(detail: "gone")
            try await test.control.press()
            try await test.control.press()
            #expect(await eventually { test.control.voice.pending && test.control.voice.state == .idle })
            #expect(test.kept == nil)
            test.stalled = []
            #expect(await test.ends()?.kind == .failed)
            #expect(test.kept == "Merge it.")
        }

        /// Kept words are the agent's draft alone: never one of the new sessions listed as unsent,
        /// neither now nor once herder starts anew.
        @Test func keptWordsAreNoNewSessionsDraft() async throws {
            let test = Control("Merge it.", fleet: try AgentSample.fleet(), sends: false)
            try await test.control.press()
            try await test.control.press()
            #expect(await test.ends()?.title == "Kept in the chat. Nothing was sent.")
            #expect(test.kept == "Merge it.")
            #expect(test.drafts.unsent.isEmpty && test.drafts.sent.isEmpty)
            let anew = PromptDrafts(directory: test.drafts.directory)
            #expect(anew.load(PromptDrafts.agentKey)?.text == "Merge it.")
            #expect(anew.unsent.isEmpty && anew.sent.isEmpty)
        }

        /// Pressed too late to take it back, it records nothing: the end of an empty recording would
        /// say that nothing was sent.
        @Test func aLatePressDoesNotHideTheMessage() async throws {
            let test = Control("Merge it.", fleet: try AgentSample.fleet())
            test.stalled = [1]
            try await test.control.press()
            try await test.control.press()
            #expect(await eventually { test.control.voice.pending && test.control.voice.state == .idle })
            let opened = test.phone.steps
            try await test.control.press()
            #expect(test.control.voice.state == .idle)
            #expect(test.phone.steps == opened)
            #expect(test.phone.shown.last == AgentControl.late(name: "Juniper"))
            test.stalled = []
            #expect(await test.ends() == AgentControl.arrived(name: "Juniper"))
            #expect(test.sent.count == 1)
        }

        /// A message kept when time ran out says nothing over the next one, arrived or not.
        @Test(arguments: [true, false]) func anEarlierMessageDoesNotEndTheNext(arrives: Bool) async throws {
            let test = Control("Merge it.", fleet: try AgentSample.fleet())
            test.stalled = [1, 2]
            if !arrives { test.refusal = HerderError.Local(detail: "gone") }
            for message in 1...2 {
                try await test.control.press()
                try await test.control.press()
                #expect(await eventually { test.control.voice.pending && test.control.voice.state == .idle })
                try await Task.sleep(for: .milliseconds(100))
                if message == 1 { test.phone.over?() }
            }
            #expect(test.phone.ended == nil)
            test.stalled = [2]
            try await Task.sleep(for: .milliseconds(500))
            #expect(test.phone.ended == nil)
            #expect(test.control.voice.pending)
            test.refusal = nil
            test.stalled = []
            #expect(await test.ends() == AgentControl.arrived(name: "Juniper"))
        }

        /// iOS puts herder to sleep before the last words are written down: they are kept unsent
        /// once it wakes, and the control works again.
        @Test func keepsWordsWrittenDownTooLate() async throws {
            let test = Control("Merge it.", fleet: try AgentSample.fleet())
            test.model.writing = true
            try await test.control.press()
            try await test.control.press()
            #expect(test.control.voice.state == .finishing)
            test.phone.over?()
            #expect(test.phone.ended == AgentControl.unfinished)
            #expect(!test.phone.awake)
            // Frozen by iOS, herder has time again only once the control asks for it.
            async let press: Void = test.control.press()
            #expect(await eventually { test.phone.awake })
            #expect(test.control.voice.state == .finishing)
            test.model.writing = false
            try await press
            // The press then listens, as whoever pressed it expects.
            #expect(test.control.voice.state == .listening)
            #expect(test.kept == "Merge it.")
            test.control.voice.cancel()
            #expect(test.sent.isEmpty)
        }

        /// A call takes the microphone while the person talks: half a sentence is never sent.
        @Test func keepsWordsThatWereCutOff() async throws {
            let test = Control("Delete the branch unless", fleet: try AgentSample.fleet())
            test.model.writing = true
            try await test.control.press()
            try await Task.sleep(for: .milliseconds(400))
            test.phone.interrupts()
            // Kept awake to write the words down.
            #expect(await eventually { test.phone.over != nil })
            try await Task.sleep(for: .seconds(3))
            test.model.writing = false
            #expect(await test.ends()?.kind == .failed)
            #expect(test.kept == "Delete the branch unless")
            #expect(test.sent.isEmpty)
        }

        /// With no agent running the words are kept.
        @Test func keepsWordsForAnAgentThatIsAway() async throws {
            let test = Control("Merge it.", fleet: try AgentSample.empty())
            try await test.control.press()
            try await test.control.press()
            #expect(await test.ends()?.kind == .failed)
            #expect(test.kept == "Merge it.")
        }

        /// Only sending: the Lock Screen says that the message arrived, and nothing of the answer
        /// or of anything else in the chat, however much comes while herder is awake.
        @Test func showsNothingOfTheChat() async throws {
            let test = Control("How is it going?", fleet: try AgentSample.fleet())
            try await test.control.press()
            try await test.control.press()
            let last = await test.ends()
            #expect(last == AgentActivityState(.ended, "Sent to Juniper", hint: "Its answer will be in the chat."))
            #expect(test.prompts.count == 1)
            #expect(test.phone.asleep)
            let shown = test.phone.shown.count
            test.agentAnswers(try #require(test.prompts.first))
            try await Task.sleep(for: .milliseconds(1_500))
            #expect(test.phone.shown.count == shown)
            #expect(test.control.voice.state == .idle)
            #expect(!test.phone.shown.contains { "\($0)".contains("merged") })
        }

        /// It sends unless the person turned that off here, whatever else they set.
        @Test func theSettingIsItsOwn() {
            let defaults = UserDefaults.standard
            defaults.removeObject(forKey: AgentControl.sendsKey)
            #expect(AgentControl.sends == AgentControl.sendsByDefault)
            defaults.set(!AgentControl.sendsByDefault, forKey: AgentControl.sendsKey)
            #expect(AgentControl.sends != AgentControl.sendsByDefault)
            defaults.removeObject(forKey: AgentControl.sendsKey)
        }
    }
}

/// When a person has stopped talking, for a recording that no button ends.
@Suite struct SpeechEndTests {
    /// How long it listens to `level`, with `words` written down, both by the second.
    private func listens(_ level: (Double) -> Float?, words: (Double) -> String = { _ in "" }) -> (SpeechEnd.End?, Double) {
        var end = SpeechEnd()
        for tick in 0..<4_000 {
            let now = Double(tick) / 20
            if let ended = end.hears(level(now), words: words(now), at: now) { return (ended, now) }
        }
        return (nil, .infinity)
    }

    /// Speech at `loud` for `seconds`, with the short gaps between words, over a place as loud as `noise`.
    private func speech(_ seconds: Double, over noise: Float, loud: Float = 0.6) -> (Double) -> Float? {
        { $0 < seconds && Int($0 * 4) % 5 != 4 ? loud : noise }
    }

    @Test func endsTwoSecondsAfterSpeech() {
        for noise in [Float(0), 0.01, 0.2] {
            let (end, at) = listens(speech(6, over: noise))
            #expect(end == .stopped && abs(at - 8) < 0.5, "over \(noise) at \(at)")
        }
        let (end, at) = listens(speech(6, over: 0.4, loud: 1))
        #expect(end == .stopped && abs(at - 8) < 0.5)
    }

    @Test func aPauseToThinkDoesNotEndIt() {
        let (end, at) = listens({ $0 < 12 && $0.truncatingRemainder(dividingBy: 3) < 1.5 ? 0.5 : 0.01 })
        #expect(end == .stopped && at > 12)
    }

    @Test func wordsCountAsSpeech() {
        let (end, at) = listens({ _ in nil }, words: { "\(Int(min($0, 10)))" })
        #expect(end == .stopped && at >= 12)
    }

    @Test func givesTheirTimeToStart() {
        #expect(listens({ _ in 0 }) .1 >= SpeechEnd.start)
    }

    /// What the microphone's levels start with, before any sound, says nothing of the place.
    @Test func aSilentStartDoesNotHideTheNoise() {
        for noise in [Float(0.05), 0.1, 0.2] {
            let talk = speech(12, over: noise)
            let (end, at) = listens({ $0 < 0.2 ? 0 : talk($0) })
            #expect(end == .stopped && abs(at - 14) < 0.5, "over \(noise) at \(at)")
        }
    }

    /// Time that the speech model takes to load is not the person's.
    @Test func waitsForTheMicrophonesLevels() {
        let talk = speech(3, over: 0.01)
        let (end, at) = listens({ $0 < 15 ? nil : talk($0 - 15) })
        #expect(end == .stopped && abs(at - 20) < 0.5)
    }

    /// Noise that never ends is not sent.
    @Test func noiseIsTooLong() {
        let (end, at) = listens({ Int($0 * 2) % 3 == 0 ? 0.05 : 0.7 })
        #expect(end == .tooLong && at == SpeechEnd.longest)
    }
}
