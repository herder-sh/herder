import AVFoundation
import Foundation
import Herder
import ImageIO
@testable import HerderKit
import SwiftUI
import Testing
import UniformTypeIdentifiers
#if os(macOS)
import AppKit
import KeyboardShortcuts
#endif

/// The person talks to their made-up agent: a microphone that hears `words`, and the commands
/// that reached the agent's machine.
@MainActor private final class Talk {
    let fleet: Fleet
    let voice: AgentVoice
    let drafts = PromptDrafts(directory: temporaryProfile())
    var sent: [CommandBody] = []
    /// Each state it came to: some last too short a time to be looked for on a busy Mac.
    private(set) var states: [AgentVoice.State] = []
    /// What the machine answers a command with.
    var refusal: (CommandBody) -> (any Error)? = { _ in nil }
    /// The connection is gone, and the client holds the command until it is back.
    var stalls = false
    private let ear: Ear

    /// What the scripted microphone and recognition do, kept where their closures reach it.
    @MainActor private final class Ear {
        var words: String
        var failure: (any Error)?
        var samples = Array(repeating: Float(0.1), count: 8_000)
        var opened = 0
        /// The system ends the recording, as when headphones come or go.
        var ends = false
        /// The recognition takes its time.
        var slow = false
        init(_ words: String) { self.words = words }
    }

    init(_ words: String, fleet: Fleet, undo: Duration = .milliseconds(20), longest: Duration = AgentVoice.longest,
         prepare: @escaping Dictation.Prepare = {}, access: AVAuthorizationStatus = .authorized) {
        self.fleet = fleet
        let ear = Ear(words)
        self.ear = ear
        voice = AgentVoice(dictation: Dictation(prepare: prepare, capture: { audio in
            ear.opened += 1
            audio.yield(ear.samples)
            if ear.ends { audio.finish() }
            return {}
        }, decode: { _, _ in
            // Detached, so that a recognition cut short waits as well.
            while ear.slow { await Task.detached { try? await Task.sleep(for: .milliseconds(20)) }.value }
            if let failure = ear.failure { throw failure }
            return ear.words
        }, authorize: { .granted }), undoTime: undo, longest: longest)
        voice.fleet = fleet
        voice.drafts = drafts
        voice.microphone = AgentVoice.Microphone(status: { access }, ask: {})
        voice.inFront = { false }
        voice.stopComposer = { false }
        voice.changed = { [weak self] in self?.states.append($0) }
        voice.post = { [weak self] _, command, _ in
            guard let self else { return }
            while stalls { await Task.detached { try? await Task.sleep(for: .milliseconds(20)) }.value }
            if let refusal = refusal(command) { throw refusal }
            sent.append(command)
        }
    }

    var opened: Int { ear.opened }
    var kept: String? { drafts.load(PromptDrafts.agentKey)?.text }
    var prompts: [String] {
        sent.compactMap { if case .sendPrompt(_, let text, _, _) = $0 { text } else { nil } }
    }

    /// The images of each message.
    var pictures: [[Herder.Image]] {
        sent.compactMap { if case .sendPrompt(_, _, let images, _) = $0 { images } else { nil } }
    }

    func hears(_ words: String) { ear.words = words }
    func fails(_ error: any Error) { ear.failure = error }
    /// More than a second of speech, enough for a preview.
    func louder() { ear.samples = Array(repeating: 0.1, count: 20_000) }
    func slows(_ slow: Bool) { ear.slow = slow }
    func breaks() { ear.ends = true }
    func hush() { ear.samples = Array(repeating: 0, count: 8_000) }

    /// Holds the key while speaking, then lets it go; `meanwhile` is done as they speak.
    func hold(_ meanwhile: () -> Void = {}) async {
        voice.press()
        #expect(voice.state == .listening)
        meanwhile()
        try? await Task.sleep(for: AgentVoice.tap + .milliseconds(150))
        voice.release()
    }

    func rests(_ state: AgentVoice.State) async -> Bool { await eventually { voice.state == state } }
    func came(to state: AgentVoice.State) async -> Bool { await eventually { states.contains(state) } }
}

extension AgentSample {
    /// A made-up picture; each `number` is another.
    static func image(_ number: Int, width: Int = 40, height: Int = 30) throws -> Herder.Image {
        let context = try #require(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
                                             space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        context.setFillColor(CGColor(red: 0.2 * CGFloat(number), green: 0.5, blue: 0.8, alpha: 1))
        context.fill(CGRect(x: 0, y: 0, width: width, height: height))
        context.setFillColor(CGColor(gray: 0.95, alpha: 1))
        context.fill(CGRect(x: width / 8, y: height / 8, width: width * 3 / 4, height: height / 2))
        let data = NSMutableData()
        let png = try #require(CGImageDestinationCreateWithData(data, UTType.png.identifier as CFString, 1, nil))
        CGImageDestinationAddImage(png, try #require(context.makeImage()), nil)
        #expect(CGImageDestinationFinalize(png))
        return Herder.Image(mediaType: "image/png", data: data as Data)
    }
}

/// In `DictationTests`, whose tests run one at a time: one dictation at a time runs in the app.
extension DictationTests {
    @MainActor @Suite(.serialized) struct AgentVoiceTests {
        /// Let go, the words go to the agent once, two seconds later.
        @Test func releaseSendsOnce() async throws {
            #expect(AgentVoice.undoTime == .seconds(2))
            let talk = Talk("How is the release going?", fleet: try AgentSample.fleet(), undo: .milliseconds(400))
            await talk.hold()
            #expect(await talk.came(to: .sent(answered: false)))
            #expect(await eventually { !talk.sent.isEmpty })
            #expect(await talk.rests(.idle))
            try await Task.sleep(for: .milliseconds(500))
            #expect(talk.prompts == ["How is the release going?"])
            #expect(talk.sent.count == 1)
            #expect(talk.kept == nil)

            let waits = Talk("Not yet.", fleet: try AgentSample.fleet(), undo: .seconds(600))
            await waits.hold()
            #expect(await waits.rests(.sent(answered: false)))
            #expect(waits.voice.canUndo)
            #expect(waits.sent.isEmpty)
        }

        /// Undo before that sends nothing, then or later, and keeps nothing.
        @Test func undoSendsNothing() async throws {
            let talk = Talk("Delete the old branch.", fleet: try AgentSample.fleet(), undo: .seconds(600))
            await talk.hold()
            #expect(await talk.rests(.sent(answered: false)))
            talk.voice.undo()
            #expect(talk.voice.state == .takenBack)
            #expect(!talk.voice.canUndo)
            // Either would send or keep what still waited.
            talk.voice.press()
            talk.voice.cancel()
            talk.voice.keepAll()
            try await Task.sleep(for: .milliseconds(300))
            #expect(talk.sent.isEmpty)
            #expect(talk.kept == nil)
        }

        /// A tap starts listening, which goes on without the key; the next one sends.
        @Test func aTapStartsAndASecondSends() async throws {
            let talk = Talk("Hello.", fleet: try AgentSample.fleet())
            talk.voice.press()
            talk.voice.release()
            #expect(talk.voice.state == .listening)
            #expect(talk.voice.tapped)
            #expect(await eventually { talk.opened == 1 })
            talk.voice.press()
            #expect(talk.voice.state == .finishing)
            // Its own release, and presses while it finishes, change nothing.
            talk.voice.release()
            talk.voice.press()
            #expect(await eventually { talk.prompts == ["Hello."] })
            #expect(talk.opened == 1)
        }

        /// Escape while herder listens sends and keeps nothing.
        @Test func escapeSendsNothing() async throws {
            let talk = Talk("Never mind.", fleet: try AgentSample.fleet())
            talk.voice.press()
            #expect(await eventually { talk.opened == 1 })
            talk.voice.cancel()
            #expect(talk.voice.state == .cancelled)
            talk.voice.release()
            try await Task.sleep(for: .milliseconds(300))
            #expect(!talk.states.contains(.finishing) && !talk.states.contains(.sent(answered: false)))
            #expect(talk.sent.isEmpty)
            #expect(talk.kept == nil)
        }

        @Test func silenceSendsNothing() async throws {
            let talk = Talk("Noise", fleet: try AgentSample.fleet())
            talk.hush()
            await talk.hold()
            #expect(await talk.came(to: .silent))
            #expect(talk.sent.isEmpty)
        }

        /// The microphone opens with the key, before the speech model has loaded; what is said
        /// meanwhile is heard.
        @Test func theFirstWordsAreHeardWhileTheModelLoads() async throws {
            let (loaded, load) = AsyncStream<Void>.makeStream()
            let talk = Talk("The first words.", fleet: try AgentSample.fleet(), prepare: { for await _ in loaded { break } })
            talk.voice.press()
            #expect(await eventually { talk.opened == 1 })
            try await Task.sleep(for: AgentVoice.tap + .milliseconds(100))
            talk.voice.release()
            #expect(talk.voice.state == .finishing)
            load.yield(())
            #expect(await eventually { talk.prompts == ["The first words."] })
        }

        /// The key again within the two seconds sends the first words at once and listens anew.
        @Test func theKeyAgainSendsWhatWaits() async throws {
            let talk = Talk("First.", fleet: try AgentSample.fleet(), undo: .seconds(600))
            await talk.hold()
            #expect(await talk.rests(.sent(answered: false)))
            talk.hears("Second.")
            talk.voice.press()
            #expect(talk.voice.state == .listening)
            #expect(await eventually { talk.prompts == ["First."] })
            talk.voice.cancel()
        }

        /// While a composer dictates, the key ends that dictation and starts nothing.
        @Test func theKeyEndsAComposersDictation() throws {
            let talk = Talk("Hello.", fleet: try AgentSample.fleet())
            var stopped = 0
            let commands = AppCommands()
            commands.dictation(UUID()) { stopped += 1 }
            talk.voice.stopComposer = { commands.stopDictating() }
            talk.voice.press()
            talk.voice.release()
            #expect(stopped == 1)
            #expect(talk.voice.state == .idle)
            #expect(talk.opened == 0)
        }

        /// Nor does the key or the microphone cut short the words a composer still writes down.
        @Test func aComposersLastWordsAreNotCutShort() async throws {
            let (done, finish) = AsyncStream<Void>.makeStream()
            var heard = "", opened = false
            let composer = Dictation(prepare: {}, capture: { audio in
                audio.yield(Array(repeating: 0.1, count: 8_000))
                opened = true
                return {}
            }, decode: { _, _ in
                for await _ in done { break }
                return "Typed by voice"
            }, authorize: { .granted })
            let job = try #require(composer.start { heard = $0 })
            #expect(await eventually { opened })
            composer.stop()
            #expect(composer.transcribing)
            let talk = Talk("Hello.", fleet: try AgentSample.fleet())
            talk.voice.press()
            talk.voice.release()
            talk.voice.toggle()
            #expect(talk.voice.state == .idle)
            finish.yield(())
            await job.value
            #expect(heard == "Typed by voice")
        }

        /// A recording the system ends while the person talks is kept, not sent.
        @Test func aBrokenRecordingIsKept() async throws {
            let talk = Talk("Half a sentence", fleet: try AgentSample.fleet())
            talk.breaks()
            talk.voice.press()
            #expect(await talk.rests(.problem(.notSent)))
            #expect(talk.kept == "Half a sentence")
            #expect(talk.sent.isEmpty)
        }

        /// Left listening, herder stops by itself and keeps what it heard, which nobody meant to send.
        @Test func aForgottenRecordingEndsAndIsKept() async throws {
            let talk = Talk("Somebody else in the room", fleet: try AgentSample.fleet(), longest: .milliseconds(600))
            talk.voice.press()
            talk.voice.release()
            #expect(talk.voice.tapped)
            #expect(await talk.came(to: .problem(.notSent)))
            #expect(talk.kept == "Somebody else in the room")
            #expect(talk.sent.isEmpty)
            #expect(!Dictation.isActive)
            // The next one is sent as ever, by the person.
            let next = Talk("Now I mean it", fleet: try AgentSample.fleet())
            await next.hold()
            #expect(await eventually { next.prompts == ["Now I mean it"] })
        }

        /// What is said answers the agent's question: a choice by its name, else in words.
        @Test func aSpokenAnswerSettlesTheQuestion() async throws {
            for (words, answer) in [("publish.", Answer.choice(index: 0)), ("Not before Friday", .text(text: "Not before Friday"))] {
                let talk = Talk(words, fleet: try AgentSample.fleet(AgentSample.waits([AgentSample.question()])))
                talk.voice.inFront = { true }
                talk.voice.pageBehind = "Skills"
                await talk.hold()
                #expect(talk.voice.question?.text == "Publish the release notes now?")
                #expect(await eventually { !talk.sent.isEmpty })
                guard case .answerQuestion(let session, let question, let said, _, _)? = talk.sent.first else {
                    Issue.record("sent \(talk.sent)")
                    continue
                }
                #expect(session == AgentSample.agent.sessionId && question == "q" && said == answer)
                #expect(talk.sent.count == 1)
            }
        }

        /// Speech never settles an approval, the agent's or a helper's, nor a helper's question:
        /// it goes to the agent as a message.
        @Test func speechNeverAnswersAnApproval() async throws {
            for fleet in [try AgentSample.fleet(AgentSample.waits([AgentSample.approval])),
                          try AgentSample.fleet(helper: AgentSample.waits([AgentSample.approval])),
                          try AgentSample.fleet(helper: AgentSample.waits([AgentSample.question()]))] {
                for words in ["Yes, allow it.", "Allow"] {
                    let talk = Talk(words, fleet: fleet)
                    await talk.hold()
                    #expect(talk.voice.question == nil)
                    #expect(await eventually { !talk.sent.isEmpty })
                    #expect(talk.prompts == [words])
                    #expect(talk.sent.count == 1)
                }
            }
        }

        /// With two questions waiting, none is answered by voice; one answered elsewhere while
        /// the person spoke takes the words as a message.
        @Test func onlyTheOneQuestionShownIsAnswered() async throws {
            let two = Talk("Publish", fleet: try AgentSample.fleet(AgentSample.waits([
                AgentSample.question(), AgentSample.question("And the post?", id: "r")])))
            await two.hold()
            #expect(await eventually { two.prompts == ["Publish"] })
            let late = Talk("Publish", fleet: try AgentSample.fleet(AgentSample.waits([AgentSample.question()])))
            late.refusal = { command in
                guard case .answerQuestion = command else { return nil }
                return HerderError.Rejected(info: ErrorInfo(code: .conflict, message: "answered already"))
            }
            await late.hold()
            #expect(await eventually { late.prompts == ["Publish"] })
            #expect(late.sent.count == 1)
        }

        /// Images added while the person speaks go with the words, marked as the chat's composer
        /// marks them, and with the next words no more.
        @Test func imagesGoWithTheWords() async throws {
            let one = try AgentSample.image(1), two = try AgentSample.image(2)
            let talk = Talk("What is wrong here?", fleet: try AgentSample.fleet())
            await talk.hold {
                talk.voice.add([one, two])
                talk.voice.add([two])
                talk.voice.removeImage(1)
            }
            #expect(await eventually { !talk.sent.isEmpty })
            #expect(talk.prompts == ["What is wrong here? [Image #1] [Image #2]"])
            #expect(talk.pictures == [[one, two]])
            #expect(await talk.rests(.idle))
            await talk.hold()
            #expect(await eventually { talk.sent.count == 2 })
            #expect(talk.pictures.last == [])
            // Nobody speaks: nothing to add to.
            #expect(await talk.rests(.idle))
            talk.voice.add([one])
            #expect(talk.voice.images.isEmpty)
        }

        /// They go without a word said, unless the person takes them back or stops.
        @Test func imagesGoAlone() async throws {
            let image = try AgentSample.image(1)
            let talk = Talk("", fleet: try AgentSample.fleet())
            talk.hush()
            await talk.hold { talk.voice.add([image]) }
            #expect(await eventually { talk.prompts == ["[Image #1]"] })
            #expect(talk.pictures == [[image]])

            let undone = Talk("Look.", fleet: try AgentSample.fleet(), undo: .seconds(600))
            await undone.hold { undone.voice.add([image]) }
            #expect(await undone.rests(.sent(answered: false)))
            undone.voice.undo()
            undone.voice.press()
            #expect(undone.voice.images.isEmpty)
            undone.voice.add([image])
            undone.voice.cancel()
            try await Task.sleep(for: .milliseconds(300))
            #expect(undone.sent.isEmpty)
            #expect(undone.kept == nil)
        }

        /// An answer to the agent's question takes them too, in words even where they name a choice.
        @Test func imagesGoWithAnAnswer() async throws {
            let image = try AgentSample.image(1)
            let talk = Talk("publish", fleet: try AgentSample.fleet(AgentSample.waits([AgentSample.question()])))
            await talk.hold { talk.voice.add([image]) }
            #expect(await eventually { !talk.sent.isEmpty })
            guard case .answerQuestion(_, _, let said, let images, _)? = talk.sent.first else {
                Issue.record("sent \(talk.sent)")
                return
            }
            #expect(said == .text(text: "publish [Image #1]"))
            #expect(images == [image])
        }

        /// What cannot be sent is in the chat with its images, numbered after those it had, also in
        /// a composer that is open.
        @Test func imagesAreKeptWhenTheSendFails() async throws {
            let one = try AgentSample.image(1), two = try AgentSample.image(2)
            let talk = Talk("And this.", fleet: try AgentSample.fleet())
            talk.drafts.save(.init(text: "[Image #1] Half a thought.", images: [one]), for: PromptDrafts.agentKey)
            var shown: [Herder.Image] = []
            talk.drafts.composer(UUID(), of: PromptDrafts.agentKey) { shown += $2 }
            talk.refusal = { _ in HerderError.Unreachable(detail: "gone") }
            await talk.hold { talk.voice.add([two]) }
            #expect(await talk.rests(.problem(.notSent)))
            #expect(talk.kept == "[Image #1] Half a thought. And this. [Image #2]")
            #expect(talk.drafts.load(PromptDrafts.agentKey)?.herderImages == [one, two])
            #expect(shown == [two])

            // herder quits as the person speaks.
            let quits = Talk("", fleet: try AgentSample.fleet())
            quits.voice.press()
            quits.voice.add([one])
            quits.voice.keepAll()
            #expect(quits.kept == "[Image #1]")
            quits.voice.cancel()
        }

        /// The words wait for an image that is still being read as the key comes up.
        @Test func aDroppedImageIsWaitedFor() async throws {
            let image = try AgentSample.image(1), data = image.data
            let provider = NSItemProvider()
            provider.registerDataRepresentation(forTypeIdentifier: UTType.png.identifier, visibility: .all) { @Sendable done in
                nonisolated(unsafe) let done = done
                DispatchQueue.global().asyncAfter(deadline: .now() + 1.2) { done(data, nil) }
                return nil
            }
            let talk = Talk("This one.", fleet: try AgentSample.fleet())
            await talk.hold { talk.voice.add([provider]) }
            #expect(await eventually { talk.prompts == ["This one. [Image #1]"] })
            #expect(talk.pictures == [[image]])

            // herder quits meanwhile: the words are written down by then, and kept.
            let quits = Talk("And this one.", fleet: try AgentSample.fleet())
            await quits.hold { quits.voice.add([provider]) }
            #expect(await eventually { quits.voice.words == "And this one." })
            quits.voice.keepAll()
            #expect(quits.kept == "And this one.")
            quits.voice.cancel()

            // One that never comes does not hold them for ever.
            let never = NSItemProvider()
            never.registerDataRepresentation(forTypeIdentifier: UTType.png.identifier, visibility: .all) { @Sendable _ in nil }
            let waits = Talk("Never mind it.", fleet: try AgentSample.fleet())
            await waits.hold { waits.voice.add([never]) }
            #expect(await waits.rests(.problem(.notSent)))
            #expect(waits.kept == "Never mind it.")
        }

        /// Picking an image goes on listening once the key is up; another file is refused, and says so.
        @Test func pickingAnImageGoesOnListening() async throws {
            let folder = temporaryProfile()
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            let picture = folder.appendingPathComponent("shot.png"), notes = folder.appendingPathComponent("notes.txt")
            try AgentSample.image(1).data.write(to: picture)
            try Data("Notes".utf8).write(to: notes)
            let talk = Talk("Look.", fleet: try AgentSample.fleet())
            await talk.hold { talk.voice.goOn() }
            #expect(talk.voice.state == .listening && talk.voice.tapped)
            talk.voice.add([picture, notes])
            #expect(talk.voice.images.count == 1)
            #expect(talk.voice.refused != nil)
            talk.voice.removeImage(0)
            #expect(talk.voice.images.isEmpty && talk.voice.refused == nil)
            talk.voice.cancel()
        }

        /// Words that cannot be sent are at the end of the draft in the agent's chat.
        @Test func wordsAreKeptWhenTheSendFails() async throws {
            let talk = Talk("Ship it on Monday.", fleet: try AgentSample.fleet())
            talk.drafts.save(.init(text: "Half a thought.", images: []), for: PromptDrafts.agentKey)
            talk.refusal = { _ in HerderError.Unreachable(detail: "gone") }
            await talk.hold()
            #expect(await talk.rests(.problem(.notSent)))
            #expect(talk.kept == "Half a thought. Ship it on Monday.")
            #expect(talk.sent.isEmpty)
        }

        /// As are those said while no agent runs, those herder quits on, and those of a recording
        /// whose recognition failed at the end.
        @Test func wordsAreNeverLost() async throws {
            let none = try AgentSample.fleet()
            var machine = AgentSample.machine()
            machine.sessions.removeFirst()
            none.setMachinesForTesting([machine])
            none.personalAgent = PersonalAgent(enabled: true, name: "Juniper", named: true, defaultName: "Collie", prompt: "")
            let away = Talk("Start the release.", fleet: none)
            await away.hold()
            #expect(await away.rests(.problem(.away)))
            #expect(away.kept == "Start the release.")

            let quits = Talk("One last thing.", fleet: try AgentSample.fleet(), undo: .seconds(600))
            await quits.hold()
            #expect(await quits.rests(.sent(answered: false)))
            quits.voice.keepAll()
            #expect(quits.kept == "One last thing.")
            #expect(quits.sent.isEmpty)

            let failing = Talk("As far as heard", fleet: try AgentSample.fleet())
            // A second of speech, which the preview writes down before the recognition fails.
            failing.louder()
            failing.voice.press()
            #expect(await eventually { !failing.voice.dictation.partial.isEmpty })
            failing.fails(HerderError.Local(detail: "the model stopped"))
            failing.voice.finish()
            #expect(await eventually { failing.states.contains { if case .problem(.recognition) = $0 { true } else { false } } })
            #expect(failing.kept == "As far as heard")
        }

        /// Words for a draft that is open go to what its composer shows, too.
        @Test func keptWordsShowInAnOpenComposer() {
            let drafts = PromptDrafts(directory: temporaryProfile())
            var shown = "Typed"
            let id = UUID()
            drafts.composer(id, of: PromptDrafts.agentKey) { words, instead, _ in shown = PromptDrafts.putting(words, to: shown, instead: instead) }
            drafts.append("and said.", to: PromptDrafts.agentKey)
            #expect(shown == "Typed and said.")
            #expect(drafts.load(PromptDrafts.agentKey)?.text == "and said.")
            // All of it, once it is written down, takes the place of its beginning.
            drafts.append("and said at last.", to: PromptDrafts.agentKey, instead: "and said.")
            #expect(shown == "Typed and said at last.")
            #expect(drafts.load(PromptDrafts.agentKey)?.text == "and said at last.")
            drafts.remove("and said at last.", from: PromptDrafts.agentKey)
            #expect(shown == "Typed")
            #expect(drafts.load(PromptDrafts.agentKey) == nil)
            drafts.composer(id, of: PromptDrafts.agentKey, add: nil)
            drafts.append("Later.", to: PromptDrafts.agentKey)
            #expect(shown == "Typed")
        }

        /// What the person changed since stays.
        @Test func onlyWhatWasPutThereIsReplaced() {
            #expect(PromptDrafts.putting("All of it.", to: "Changed since", instead: "All") == "Changed since All of it.")
            #expect(PromptDrafts.putting("", to: "Changed since ", instead: "All") == "Changed since ")
            #expect(PromptDrafts.putting("", to: "Mine. All", instead: "All") == "Mine.")
        }

        /// iOS ends the app's time with words on their way: they are kept, and leave the draft
        /// again if they went after all.
        @Test func wordsThatWentAfterAllLeaveTheDraft() async throws {
            let talk = Talk("Ship it.", fleet: try AgentSample.fleet())
            talk.drafts.save(.init(text: "Half a thought.", images: []), for: PromptDrafts.agentKey)
            talk.stalls = true
            await talk.hold()
            #expect(await talk.came(to: .sent(answered: false)))
            #expect(await talk.rests(.idle))
            talk.voice.keepAll()
            #expect(talk.kept == "Half a thought. Ship it.")
            talk.stalls = false
            #expect(await eventually { talk.kept == "Half a thought." })
            #expect(talk.prompts == ["Ship it."])

            let fails = Talk("Ship it.", fleet: try AgentSample.fleet())
            fails.stalls = true
            fails.refusal = { _ in HerderError.Unreachable(detail: "gone") }
            await fails.hold()
            #expect(await fails.came(to: .sent(answered: false)))
            #expect(await fails.rests(.idle))
            fails.voice.keepAll()
            fails.stalls = false
            #expect(await fails.came(to: .problem(.notSent)))
            #expect(fails.kept == "Ship it.")
        }

        /// Why nothing was sent waits for the person to be back.
        @Test func whatHappenedWaitsWhileNobodySeesIt() async throws {
            let talk = Talk("Half a sentence", fleet: try AgentSample.fleet())
            talk.voice.toggle()
            #expect(await eventually { talk.opened == 1 })
            _ = talk.voice.leaves()
            #expect(await talk.came(to: .problem(.notSent)))
            try await Task.sleep(for: AgentVoice.answerTime + .seconds(1))
            #expect(talk.voice.state == .problem(.notSent))
            // Back in herder, with a sheet still over it.
            _ = talk.voice.leaves(.covered)
            talk.voice.returns()
            try await Task.sleep(for: AgentVoice.answerTime + .seconds(1))
            #expect(talk.voice.state == .problem(.notSent))
            talk.voice.returns(.covered)
            #expect(talk.voice.state == .problem(.notSent))
            #expect(await talk.rests(.idle))
        }

        /// Cancel takes back what was kept of the words so far, too.
        @Test func cancelKeepsNothingOfTheWordsSoFar() async throws {
            let talk = Talk("Merge it", fleet: try AgentSample.fleet())
            talk.louder()
            talk.voice.toggle()
            #expect(await eventually { !talk.voice.dictation.partial.isEmpty })
            talk.slows(true)
            talk.voice.toggle()
            _ = talk.voice.leaves()
            talk.voice.keepAll()
            #expect(talk.kept == "Merge it")
            talk.voice.cancel()
            talk.slows(false)
            #expect(talk.kept == nil)
            #expect(talk.voice.state == .cancelled)
        }

        /// The answer shows once it comes; one from before the words, first heard of later, does not.
        @Test func onlyANewAnswerShows() async throws {
            let fleet = try AgentSample.empty()
            fleet.setMachinesForTesting([AgentSample.machine()])
            fleet.personalAgent = PersonalAgent(enabled: true, name: "Juniper", named: true, defaultName: "Collie", prompt: "")
            let talk = Talk("Is it merged?", fleet: fleet)
            await talk.hold()
            #expect(await eventually { talk.sent.count == 1 })
            var script = Script(AgentSample.agent.sessionId, host: AgentSample.agent.hostId)
            let old = [AgentScript.created] + AgentScript.turn("t1", [AgentScript.asks("t1", "Hello")], [AgentScript.says("t1", "An older answer.")])
            fleet.applyForTesting(SessionUpdate(events: old.map { script.event($0) }, streaming: []), to: AgentSample.agent)
            // Again while a busy Mac has yet to look at the older one.
            for turn in 2..<20 where !talk.states.contains(.answer("It is merged.")) {
                try await Task.sleep(for: .seconds(2))
                #expect(!talk.states.contains(.answer("An older answer.")))
                let id = "t\(turn)"
                let new = AgentScript.turn(id, [AgentScript.asks(id, "Is it merged?")], [AgentScript.says(id, "It is merged.")])
                fleet.applyForTesting(SessionUpdate(events: new.map { script.event($0) }, streaming: []), to: AgentSample.agent)
            }
            #expect(await talk.came(to: .answer("It is merged.")))
        }

        /// What shows of an answer has no Markdown marks.
        @Test func anAnswerShowsPlainly() {
            #expect(AgentVoice.brief("## **Merged**\n\n- `fix/sign-in`\n- [the notes](https://example.com)\nMore")
                == "Merged\nfix/sign-in\nthe notes")
        }

        /// Without the microphone, a hub or an agent that is on, it says so and records nothing.
        @Test func whatIsMissingIsSaid() async throws {
            let refused = Talk("Hello.", fleet: try AgentSample.fleet(), access: .denied)
            refused.voice.press()
            #expect(refused.voice.state == .problem(.microphoneRefused))
            #expect(refused.voice.state != .listening)
            // The first press only asks.
            let asked = Talk("Hello.", fleet: try AgentSample.fleet(), access: .notDetermined)
            asked.voice.press()
            #expect(asked.voice.state == .idle)
            let none = Talk("Hello.", fleet: try AgentSample.empty())
            none.voice.press()
            #expect(none.voice.state == .problem(.noHub))
            let off = try AgentSample.fleet()
            var machine = AgentSample.machine()
            machine.sessions.removeFirst()
            off.setMachinesForTesting([machine])
            off.personalAgent = PersonalAgent(name: "Collie", named: false, defaultName: "Collie", prompt: "")
            let switchedOff = Talk("Hello.", fleet: off)
            switchedOff.voice.press()
            #expect(switchedOff.voice.state == .problem(.off))
            for talk in [refused, asked, none, switchedOff] { #expect(talk.opened == 0) }
        }

        /// The iPhone's app leaves the screen: what is being said is kept, and what was sent goes
        /// at once.
        @Test func leavingKeepsWhatIsSaidAndSendsWhatWasSent() async throws {
            let talking = Talk("Half a sentence", fleet: try AgentSample.fleet())
            talking.voice.toggle()
            #expect(await eventually { talking.opened == 1 })
            let writing = talking.voice.leaves()
            #expect(writing)
            #expect(await talking.rests(.problem(.notSent)))
            #expect(talking.kept == "Half a sentence")
            #expect(talking.sent.isEmpty)
            let over = talking.voice.leaves()
            #expect(!over)

            // Send, then gone while the last words are still written down.
            let quick = Talk("On my way out.", fleet: try AgentSample.fleet(), undo: .seconds(600))
            quick.voice.toggle()
            #expect(await eventually { quick.opened == 1 })
            quick.voice.toggle()
            #expect(quick.voice.state == .finishing)
            _ = quick.voice.leaves()
            #expect(await eventually { quick.prompts == ["On my way out."] })
            #expect(await eventually { quick.kept == nil })

            let sent = Talk("Ship it.", fleet: try AgentSample.fleet(), undo: .seconds(600))
            await sent.hold()
            #expect(await sent.rests(.sent(answered: false)))
            let goes = sent.voice.leaves()
            #expect(goes)
            #expect(await eventually { sent.prompts == ["Ship it."] })
            #expect(await eventually { sent.kept == nil })
        }

        /// The person can end herder once it is off the screen, before what was sent has arrived: it
        /// is in the draft until it has, and not while they are back to send it again.
        @Test func whatIsOnItsWayIsInTheDraftWhileHerderIsAway() async throws {
            let talk = Talk("Ship it.", fleet: try AgentSample.fleet(), undo: .seconds(600))
            talk.drafts.save(.init(text: "Half a thought.", images: []), for: PromptDrafts.agentKey)
            talk.stalls = true
            await talk.hold()
            #expect(await talk.rests(.sent(answered: false)))
            let goes = talk.voice.leaves()
            #expect(goes)
            #expect(talk.kept == "Half a thought. Ship it.")
            talk.voice.returns()
            #expect(talk.kept == "Half a thought.")
            let still = talk.voice.leaves()
            #expect(still)
            #expect(talk.kept == "Half a thought. Ship it.")
            // iOS's time ends too, and the person is back before it has arrived.
            talk.voice.keepAll()
            #expect(talk.kept == "Half a thought. Ship it.")
            talk.voice.returns()
            #expect(talk.kept == "Half a thought.")
            _ = talk.voice.leaves()
            #expect(talk.kept == "Half a thought. Ship it.")
            talk.stalls = false
            #expect(await eventually { talk.kept == "Half a thought." })
            #expect(talk.prompts == ["Ship it."])
        }

        /// iOS ends the app's time before the last words are written down: they are kept, whole and
        /// once, when it wakes, and herder listens again.
        @Test func wordsWrittenDownTooLateAreKept() async throws {
            let talk = Talk("Merge it", fleet: try AgentSample.fleet())
            talk.drafts.save(.init(text: "Half a thought.", images: []), for: PromptDrafts.agentKey)
            talk.louder()
            talk.voice.toggle()
            #expect(await eventually { talk.voice.dictation.partial == "Merge it" })
            talk.hears("Merge it once it is green.")
            talk.slows(true)
            talk.voice.toggle()
            _ = talk.voice.leaves()
            talk.voice.keepAll()
            #expect(talk.voice.state == .finishing)
            #expect(talk.kept == "Half a thought. Merge it")
            talk.slows(false)
            #expect(await talk.rests(.problem(.notSent)))
            #expect(talk.kept == "Half a thought. Merge it once it is green.")
            #expect(talk.sent.isEmpty)
            talk.voice.start()
            #expect(talk.voice.state == .listening)
            talk.voice.cancel()
        }

        /// Talk to your agent, from the Action button or Siri, listens, and waits for a machine
        /// only while herder cannot know yet whether there is an agent.
        @Test func theActionListensOnce() async throws {
            let fleet = try AgentSample.fleet()
            #expect(CommandRoute(.talkToAgent, fleet: fleet, item: .board) == .talk)
            let cold = try AgentSample.empty()
            #expect(CommandRoute(.talkToAgent, fleet: cold, item: .board) == .talk)
            cold.setMachinesForTesting([machine("studio", name: "studio", sessions: [], connection: .connecting)])
            #expect(CommandRoute(.talkToAgent, fleet: cold, item: .board) == .wait)
            // Nor does it listen unasked once it has waited for too long.
            let commands = AppCommands()
            commands.send(.talkToAgent)
            commands.forgetTalk()
            #expect(commands.take() == nil)
            let talk = Talk("Hello.", fleet: fleet)
            talk.voice.start()
            #expect(await eventually { talk.opened == 1 })
            talk.voice.start()
            #expect(talk.voice.state == .listening)
            talk.voice.finish()
            #expect(await eventually { talk.prompts == ["Hello."] })
        }

        /// The words name herder's page only while herder is in front, and until it is taken off.
        @Test func thePageGoesWithTheWordsOnlyInHerder() async throws {
            let talk = Talk("What is this?", fleet: try AgentSample.fleet())
            talk.voice.pageBehind = "Skills"
            await talk.hold()
            #expect(await eventually { talk.sent.count == 1 })
            talk.voice.inFront = { true }
            await talk.hold()
            #expect(await eventually { talk.sent.count == 2 })
            talk.voice.press()
            #expect(talk.voice.page == "Skills")
            talk.voice.dropPage()
            try await Task.sleep(for: AgentVoice.tap + .milliseconds(100))
            talk.voice.release()
            #expect(await eventually { talk.sent.count == 3 })
            #expect(talk.prompts == ["What is this?", "What is this?\n\n(On screen in herder: Skills)", "What is this?"])
        }

        /// Whether to open at login is asked after words sent with the key, not from the line's
        /// microphone.
        @Test func openingAtLoginIsAskedAfterTheKeySent() async throws {
            let talk = Talk("Hello.", fleet: try AgentSample.fleet())
            var asked = 0
            talk.voice.asksLogin = { asked += 1; return true }
            talk.voice.toggle()
            #expect(await eventually { talk.opened == 1 })
            talk.voice.toggle()
            #expect(await eventually { talk.sent.count == 1 })
            #expect(asked == 0)
            #expect(await talk.rests(.idle))
            await talk.hold()
            #expect(await talk.came(to: .askLogin))
            talk.voice.dismiss()
            #expect(talk.voice.state == .idle)
        }

        /// It follows the dictation settings and needs none of them: a Whisper model that is not
        /// here leaves it to Apple's recognition.
        @Test func speechFollowsTheDictationSettings() throws {
            let suite = "agent-voice-\(UUID().uuidString)"
            let defaults = try #require(UserDefaults(suiteName: suite))
            defer { defaults.removePersistentDomain(forName: suite) }
            func chosen(installed: Bool) -> AgentVoice.Speech { AgentVoice.Speech.chosen(defaults, installed: { _ in installed }) }
            #expect(chosen(installed: false) == AgentVoice.Speech())
            defaults.set("whisper", forKey: Dictation.Engine.preferenceKey)
            defaults.set("small", forKey: ComposerWhisper.Model.preferenceKey)
            defaults.set("lt", forKey: "dictationLanguage")
            #expect(chosen(installed: false) == AgentVoice.Speech())
            #expect(chosen(installed: true)
                == AgentVoice.Speech(engine: .whisper, language: "lt", preferred: [], model: .small))
        }

        #if os(macOS)
        /// Dictating in a composer never ends what is being said to the agent.
        @Test func aComposerWaitsForTheAgentsWords() async throws {
            let composer = ComposerBox(
                text: .constant(""), images: .constant([]), files: .constant([]), placeholder: "Ask anything", models: [],
                current: ModelCatalog.Choice(provider: "claude", model: "opus"), mode: .ask, running: false,
                choose: { _ in }, setMode: { _ in }, send: {}, stop: {}
            ) { EmptyView() }
            let host = NSHostingView(rootView: composer.environment(\.focusesPrompt, false).frame(width: 600, height: 200))
            host.frame = CGRect(x: 0, y: 0, width: 600, height: 200)
            let window = NSWindow(contentRect: host.frame, styleMask: [.borderless], backing: .buffered, defer: false)
            window.isReleasedWhenClosed = false
            window.contentView = host
            defer { window.close() }
            let commands = AppCommands.shared
            try #require(await eventually {
                host.layoutSubtreeIfNeeded()
                return commands.composing
            })
            for state in [AgentVoice.State.listening, .finishing] {
                AgentVoice.shared.setForTesting(state)
                commands.dictateInComposer()
                AgentVoice.shared.setForTesting(.idle)
                #expect(!Dictation.isActive)
            }
        }

        /// The key is a shortcut like the others: Settings changes it, and says what has it.
        @Test func theKeyCanBeChanged() {
            let name = Shortcut.talkToAgent.name
            defer { KeyboardShortcuts.reset(name) }
            let keymap = Keymap()
            #expect(keymap.label(.talkToAgent) == "⌃⇧⌘ Space")
            KeyboardShortcuts.setShortcut(.init(.j, modifiers: [.control, .option]), for: name)
            keymap.reload()
            #expect(keymap.label(.talkToAgent) == "⌃⌥J")
            #expect(keymap.conflict(KeyboardShortcut("j", modifiers: [.control, .option]), for: .dictate) == .talkToAgent)
            KeyboardShortcuts.setShortcut(nil, for: name)
            keymap.reload()
            #expect(keymap.label(.talkToAgent) == nil)
        }

        /// Escape comes with the modifiers of the key that is still held.
        @Test func escapeWorksWhileTheKeyIsHeld() throws {
            let escape = try #require(AgentVoiceMac.pressing(.init(.escape, modifiers: []), with: .init(.space, modifiers: [.control, .shift, .command])))
            #expect(escape == .init(.escape, modifiers: [.control, .shift, .command]))
            #expect(AgentVoiceMac.pressing(.init(.escape, modifiers: []), with: .init(.f5)) == nil)
            #expect(AgentVoiceMac.pressing(.init(.escape, modifiers: []), with: nil) == nil)
            // Escape with the same modifiers is the key itself then.
            #expect(AgentVoiceMac.pressing(.init(.escape, modifiers: []), with: .init(.escape, modifiers: [.control])) == nil)
            // As does the V of ⌘V.
            #expect(AgentVoiceMac.pressing(.init(.v, modifiers: .command), with: .init(.space, modifiers: [.control, .shift, .command]))
                == .init(.v, modifiers: [.control, .shift, .command]))
            // With ⌘ alone it is ⌘V, which would paste twice.
            #expect(AgentVoiceMac.pressing(.init(.v, modifiers: .command), with: .init(.f5, modifiers: .command)) == nil)
        }

        /// The app in front keeps ⌘V unless herder listens and there is an image to paste.
        @Test func pastingIsTheAppsInFrontUnlessItAddsAnImage() {
            #expect(AgentVoiceMac.takes(.listening, picking: false, image: true) == (true, true))
            #expect(AgentVoiceMac.takes(.listening, picking: false, image: false) == (true, false))
            #expect(AgentVoiceMac.takes(.listening, picking: true, image: true) == (false, false))
            for state in [AgentVoice.State.idle, .finishing, .sent(answered: false), .askLogin, .answer("Done.")] {
                #expect(AgentVoiceMac.takes(state, picking: false, image: true) == (false, false))
            }
        }

        /// The attach button works while ⌃ of the talk key is down, which makes a click a menu's.
        @Test func aClickWithControlDownIsAClick() throws {
            let click = try #require(NSEvent.mouseEvent(with: .leftMouseDown, location: NSPoint(x: 3, y: 4), modifierFlags: [.control, .shift],
                                                        timestamp: 1, windowNumber: 0, context: nil, eventNumber: 2, clickCount: 1, pressure: 1))
            let plain = CapsulePanel.plain(click)
            #expect(plain.type == .leftMouseDown && plain.locationInWindow == click.locationInWindow && plain.clickCount == 1)
            #expect(!plain.modifierFlags.contains(.control) && plain.modifierFlags.contains(.shift))
        }

        @Test func theMenuBarMarkIsAmberOnlyWhenTheAgentNeedsYou() throws {
            #expect(try #require(AgentVoiceMac.image("Juniper", attention: false)).isTemplate)
            #expect(try !#require(AgentVoiceMac.image("Juniper", attention: true)).isTemplate)
            #expect(AgentVoiceMac.image("Šarūnas", attention: false) != nil)
        }
        #endif
    }
}

#if os(macOS)
/// Draws each state of the capsule in light and dark, as it hangs under the menu bar. Attaches
/// each; with `HERDER_SCREENSHOT_DIR` set, also writes them there as
/// `agent-voice-<states>-<appearance>.png`, the iPhone's card with `iphone-` before the states. Everything in them is made up.
@MainActor @Suite(.serialized) struct AgentVoiceScreenshotTests {
    @Test(arguments: ["dark", "light"])
    func drawsEveryState(appearance: String) async throws {
        let answer = "The sign-in fix is merged, and the release notes are ready.\n\nShall I publish them?"
        let sheets: [(String, [AgentVoice])] = [
            ("talking", [voice(.listening), voice(.listening, page: "Add a dark theme", tapped: true), voice(.listening, question: true),
                         voice(.finishing), voice(.sent(answered: false), undo: true), voice(.sent(answered: true), undo: true),
                         voice(.answer(answer))]),
            ("ends", [voice(.takenBack), voice(.cancelled), voice(.silent), voice(.askLogin), voice(.problem(.away)),
                      voice(.problem(.notSent))]),
            ("problems", [voice(.problem(.microphoneRefused)), voice(.problem(.microphone("The microphone could not start. Another app may be using it."))),
                          voice(.problem(.recognition("No speech model for this language."))), voice(.problem(.noHub)), voice(.problem(.off))]),
        ]
        let shots = try [AgentSample.image(1, width: 640, height: 400), AgentSample.image(2, width: 300, height: 400)]
        let images = [voice(.listening, tapped: true, images: shots),
                      voice(.listening, question: true, images: [shots[0]], refused: "Only images go with what you say. Add other files in the chat."),
                      voice(.finishing, images: shots)]
        try await shoot(VStack(spacing: Space.p20) {
            AgentCapsule(voice: voice(.listening), name: "Juniper", key: "⌃⇧⌘ Space", pasteKey: "V") { _ in }
            ForEach(images.indices, id: \.self) { index in
                AgentCapsule(voice: images[index], name: "Juniper", key: "⌃⇧⌘ Space", pasteKey: "⌘V") { _ in }
            }
        }, width: 520, named: "images", appearance: appearance)
        for (name, voices) in sheets {
            for inApp in [false, true] {
                try await shoot(VStack(spacing: Space.p20) {
                    ForEach(voices.indices, id: \.self) { index in
                        AgentCapsule(voice: voices[index], name: "Juniper", key: inApp ? nil : "⌃⇧⌘ Space", inApp: inApp) { _ in }
                    }
                }, width: inApp ? 393 : 520, named: inApp ? "iphone-\(name)" : name, appearance: appearance)
            }
        }
    }

    private func voice(_ state: AgentVoice.State, question: Bool = false, page: String? = nil, tapped: Bool = false,
                       undo: Bool = false, images: [Herder.Image] = [], refused: String? = nil) -> AgentVoice {
        let voice = AgentVoice()
        let asked = AgentVoice.Question(id: "q", text: "Publish the release notes now?", choices: ["Publish", "Wait"])
        voice.setForTesting(state, question: question ? asked : nil, page: page, tapped: tapped, undo: undo, images: images, refused: refused)
        return voice
    }

    private func shoot(_ content: some View, width: CGFloat, named name: String, appearance: String) async throws {
        let dark = appearance == "dark", size = CGSize(width: width, height: 1000)
        let host = NSHostingView(rootView: content.padding(Space.p20).frame(width: size.width, height: size.height, alignment: .top)
            .background(.ground)
            .environment(\.colorScheme, dark ? .dark : .light))
        host.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
        host.frame = NSRect(origin: .zero, size: size)
        let window = NSWindow(contentRect: host.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.contentView = host
        for _ in 0..<5 {
            host.layoutSubtreeIfNeeded()
            try await Task.sleep(for: .milliseconds(100))
        }
        let rep = try #require(host.bitmapImageRepForCachingDisplay(in: host.bounds))
        host.cacheDisplay(in: host.bounds, to: rep)
        let png = try #require(rep.representation(using: .png, properties: [:]))
        let file = "agent-voice-\(name)-\(appearance).png"
        Attachment.record(png, named: file)
        if let dir = ProcessInfo.processInfo.environment["HERDER_SCREENSHOT_DIR"] {
            try png.write(to: URL(fileURLWithPath: dir).appendingPathComponent(file))
        }
    }
}
#endif
