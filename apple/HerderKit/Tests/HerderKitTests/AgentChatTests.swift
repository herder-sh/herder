import Foundation
import Herder
@testable import HerderKit
import Testing

/// Events of a personal agent's chat, made up.
enum AgentScript {
    static let created = EventBody.sessionCreated(
        repo: "/src/demo", worktree: "/wt/demo", branch: nil, provider: "claude", accountId: "main", model: "opus",
        permissionMode: .fullAccess, parent: nil, parentHost: nil, task: nil, failoverPin: nil, chat: true, origin: nil,
        personalAgent: "p1", scheduleRun: nil)

    static let message = AgentMessage(
        senderSessionId: "helper", messageId: "herder-note:helper:9", hopCount: 1, permissionCeiling: .fullAccess,
        note: NoteAbout(line: "PR 1342 helper finished", request: nil))

    static func item(_ turn: String, _ id: String, _ body: ItemBody, note: Bool = false) -> Item {
        Item(agentMessage: note ? message : nil, parentCallId: nil, id: id, turnId: turn, body: body)
    }

    static func note(_ turn: String, _ text: String = "[herder] Your helper finished a turn.", id: String = "n") -> EventBody {
        .itemAdded(item: item(turn, id, .userMessage(text: text, attachments: []), note: true))
    }

    static func asks(_ turn: String, _ text: String, id: String = "u") -> EventBody {
        .itemAdded(item: item(turn, id, .userMessage(text: text, attachments: [])))
    }

    static func says(_ turn: String, _ text: String, id: String = "a") -> EventBody {
        .itemAdded(item: item(turn, id, .assistantMessage(text: text)))
    }

    static func runs(_ turn: String, id: String = "c") -> [EventBody] {
        [.itemAdded(item: item(turn, id, .toolCall(name: "Bash", input: #"{"command":"gh pr view 1342"}"#))),
         .itemAdded(item: item(turn, id + "r", .toolResult(callId: id, output: "merged", isError: false)))]
    }

    /// A turn from the status that starts it to the one that ends it, as a machine journals it.
    static func turn(_ turn: String, _ prompts: [EventBody], _ rest: [EventBody], ends: Bool = true) -> [EventBody] {
        [.sessionStatusChanged(status: .running, retryAt: nil)] + prompts + [.turnStarted(turnId: turn)] + rest
            + (ends ? [.turnCompleted(turnId: turn, usage: nil), .sessionStatusChanged(status: .idle, retryAt: nil)] : [])
    }

    static func quiet(_ turn: String) -> [EventBody] {
        self.turn(turn, [note(turn)], runs(turn) + [says(turn, "(quiet)")])
    }
}

/// What a personal agent's chat shows of its turns; see `AgentChat`.
@MainActor struct AgentChatTests {
    private typealias Chat = AgentScript

    /// The transcript in words, a block each.
    private func shown(_ model: SessionModel, activity: Bool = false, queue: [QueuedPrompt] = []) -> [String] {
        Transcript.collapsed(model, queue: queue, activity: activity).map { block in
            switch block {
            case .user(_, let text, _, _, let from, _): from == nil ? "me: \(text)" : "raw: \(text)"
            case .assistant(_, let text, _): "agent: \(text)"
            case .note(_, let line, _): "note: \(line)"
            case .work: "work"
            case .working: "working"
            case .failure: "failure"
            case .notice(let notice): "notice: \(notice.text)"
            case .held(_, let text): "held: \(text)"
            default: String(block.id.prefix { $0 != "-" })
            }
        }
    }

    /// What was said has its own turn's reply: not an older one's to the same words, nor what the
    /// agent said meanwhile to somebody else.
    @Test func theAnswerIsToWhatWasAsked() {
        var script = Script()
        var model = script.model([Chat.created] + Chat.turn("t1", [Chat.asks("t1", "How is it going?")], [Chat.says("t1", "Slowly.")]))
        #expect(model.times(asked: "How is it going?") == 1)
        #expect(model.answer(to: "How is it going?") == "Slowly.")
        func then(_ bodies: [EventBody]) { model.apply(SessionUpdate(events: bodies.map { script.event($0) }, streaming: [])) }
        then(Chat.turn("t2", [Chat.asks("t2", "And the other?")], [Chat.says("t2", "Merged.")]))
        #expect(model.answer(to: "How is it going?") == "Slowly.")
        then(Chat.turn("t3", [Chat.asks("t3", "How is it going?")], Chat.runs("t3") + [Chat.says("t3", "Nearly done.")], ends: false))
        #expect(model.times(asked: "How is it going?") == 2)
        #expect(model.answer(to: "How is it going?") == nil)
        then([.turnCompleted(turnId: "t3", usage: nil), .sessionStatusChanged(status: .idle, retryAt: nil)])
        #expect(model.answer(to: "How is it going?") == "Nearly done.")
        #expect(model.answer(to: "Never asked") == nil)
    }

    @Test func aQuietExchangeNeverShows() {
        var script = Script()
        var model = script.model([Chat.created] + Chat.turn("t1", [Chat.asks("t1", "Fix the login page.")],
                                                            [Chat.says("t1", "On it.")]))
        let before = ["me: Fix the login page.", "agent: On it."]
        #expect(shown(model) == before)
        // Event by event, and with what streams between them, nothing of it flashes up.
        let quiet = Chat.turn("t2", [Chat.note("t2")], Chat.runs("t2") + [
            .childSpawned(childSessionId: "h", hostId: nil, task: "Fix the login page"),
            .accountSwitched(accountId: "other"), .permissionModeChanged(mode: .ask),
            .childReported(childSessionId: "h", turnId: "x", summary: "Done."),
            Chat.says("t2", "Let me look.", id: "p"), Chat.says("t2", "(quiet)"),
        ])
        for body in quiet {
            model.apply(script.event(body))
            #expect(shown(model) == before, "after \(body)")
            #expect(model.activity == "On it.")
            guard model.turn == "t2" else { continue }
            var streaming = model
            for text in ["", "(qui", "(quiet)"] {
                streaming.apply(SessionUpdate(events: [], streaming: [Chat.item("t2", "s", .assistantMessage(text: text)),
                                                                      Chat.item("t2", "s2", .reasoning(text: "Hm"))]))
                #expect(shown(streaming) == before)
                #expect(streaming.activity == "On it.")
            }
        }
        #expect(model.lastMessage == "On it.")
        #expect(WatchView.reply(model, key: script.key).text == "On it.")
    }

    @Test func aNoteWithAnAnswerFoldsIntoALine() {
        var script = Script()
        var model = script.model([Chat.created] + Chat.turn(
            "t1", [Chat.note("t1", "[herder] The raw note")], Chat.runs("t1") + [Chat.says("t1", "Let me look.", id: "p"),
                                                                                 Chat.says("t1", "It is merged.")], ends: false))
        #expect(shown(model).isEmpty)
        model.apply(script.event(.turnCompleted(turnId: "t1", usage: nil)))
        #expect(shown(model) == ["note: PR 1342 helper finished", "agent: It is merged."])
        #expect(model.lastMessage == "It is merged.")
        // The line opens to the note as it was sent, and a find for its words opens it.
        guard case .note(let id, _, let text)? = Transcript.collapsed(model).first else { return }
        #expect(text == "[herder] The raw note")
        #expect(TranscriptFind().opens(Transcript.collapsed(model)[0]) == [id])
        #expect(TranscriptFind(query: "raw note").matches(Transcript.collapsed(model)) == [id])
        #expect(Checkpoints(Transcript.collapsed(model)).items.isEmpty)
    }

    @Test func aPersonsMessageAlwaysShows() {
        // Queued next to a quiet exchange: a turn of its own.
        var script = Script()
        var model = script.model([Chat.created] + Chat.quiet("t1")
            + Chat.turn("t2", [Chat.asks("t2", "How is it going?")], Chat.runs("t2") + [Chat.says("t2", "Well.")]))
        #expect(shown(model) == ["me: How is it going?", "work", "agent: Well."])
        // In one turn with a note, whichever came first, running and done, whatever it answers.
        for prompts in [[Chat.note("t3"), Chat.asks("t3", "And now?")], [Chat.asks("t3", "And now?"), Chat.note("t3")]] {
            var script = Script()
            var model = script.model([Chat.created] + Chat.turn("t3", prompts, [], ends: false))
            #expect(shown(model).contains("me: And now?"))
            #expect(shown(model).contains("note: PR 1342 helper finished"))
            #expect(shown(model).last == "working")
            model.apply(script.event(Chat.says("t3", "(quiet)")))
            model.apply(script.event(.turnCompleted(turnId: "t3", usage: nil)))
            #expect(shown(model).contains("me: And now?"))
        }
        // On its way while a quiet turn runs, which is then what it waits for.
        for body in Chat.turn("t4", [Chat.note("t4")], Chat.runs("t4"), ends: false) { model.apply(script.event(body)) }
        #expect(!model.working([], activity: false))
        #expect(shown(model) == ["me: How is it going?", "work", "agent: Well."])
        model.outbox = [Outgoing(text: "One more thing", state: .delivered)]
        #expect(shown(model) == ["me: How is it going?", "work", "agent: Well.", "working", "me: One more thing"])
        // The machine took it, behind a note of herder's.
        model.outbox = []
        var queue = [QueuedPrompt(promptId: "1", text: "[herder] A note", images: 0, by: nil, agentMessage: Chat.message)]
        #expect(!model.working(queue, activity: false))
        #expect(model.working(queue, activity: true))
        queue.append(QueuedPrompt(promptId: "2", text: "One more thing", images: 0, by: nil, agentMessage: nil))
        #expect(model.working(queue, activity: false))
        #expect(shown(model, queue: queue).last == "working")
    }

    /// The header says that the session runs only for a turn the chat shows, or one the person
    /// waits behind: at no event of a quiet turn, nor before a turn's prompt is known.
    @Test func theHeaderDoesNotRunForAHiddenTurn() {
        var script = Script(), other = Script()
        var chat = script.model([Chat.created]), ordinary = other.model([created()])
        for body in Chat.quiet("t1") {
            chat.apply(script.event(body))
            ordinary.apply(other.event(body))
            #expect(chat.headerState([], activity: false) == .idle, "after \(body)")
            #expect(chat.agentState([], activity: false) == nil, "after \(body)")
            // With the activity, and in an ordinary session, as ever.
            #expect(chat.headerState([], activity: true) == chat.state)
            #expect(ordinary.headerState([], activity: false) == ordinary.state)
        }
        let mine = Chat.turn("t2", [Chat.asks("t2", "How is it going?")], [], ends: false)
        chat.apply(script.event(mine[0]))
        #expect(chat.state == .running)
        #expect(chat.headerState([], activity: false) == .idle)
        for body in mine.dropFirst() { chat.apply(script.event(body)) }
        #expect(chat.headerState([], activity: false) == .running)
        // Behind a quiet turn, the person's message is what it says it works for.
        for body in [EventBody.turnCompleted(turnId: "t2", usage: nil)] + Chat.turn("t3", [Chat.note("t3")], [], ends: false) {
            chat.apply(script.event(body))
        }
        #expect(chat.headerState([], activity: false) == .idle)
        #expect(chat.headerState([Self.waiting], activity: false) == .running)
        // What needs the person is said whatever runs.
        chat.apply(script.event(.sessionStatusChanged(status: .needsYou, retryAt: nil)))
        #expect(chat.headerState([], activity: false) == .needsYou)
    }

    /// The composer offers to queue only behind a turn the chat shows.
    @Test func theComposerDoesNotQueueBehindAHiddenTurn() {
        let (ask, queue) = ("Ask for changes or send a follow-up", "Queue a follow-up…")
        var script = Script(), other = Script()
        let hidden = Chat.turn("t1", [Chat.note("t1")], Chat.runs("t1"), ends: false)
        var chat = script.model([Chat.created] + hidden)
        #expect(chat.composerHint([], activity: false) == ask)
        #expect(chat.composerHint([], activity: true) == queue)
        #expect(chat.composerHint([Self.waiting], activity: false) == queue)
        #expect(other.model([created()] + hidden).composerHint([], activity: false) == queue)
        for body in [EventBody.turnCompleted(turnId: "t1", usage: nil)] + Chat.turn("t2", [Chat.asks("t2", "Hi")], [], ends: false) {
            chat.apply(script.event(body))
        }
        #expect(chat.composerHint([], activity: false) == queue)
    }

    private static let waiting = QueuedPrompt(promptId: "1", text: "One more thing", images: 0, by: nil, agentMessage: nil)

    @Test func aFailedTurnStaysInView() {
        var script = Script()
        let failed = EventBody.turnFailed(turnId: "t1", error: TurnError(class: .fatal, message: "The CLI stopped"))
        var model = script.model([Chat.created] + Chat.turn("t1", [Chat.note("t1")], Chat.runs("t1") + [failed], ends: false))
        #expect(shown(model) == ["note: PR 1342 helper finished", "failure"])
        // Resolved by a quiet turn, it reads as its line.
        for body in Chat.quiet("t2") { model.apply(script.event(body)) }
        #expect(model.standingFailure == nil)
        #expect(shown(model) == ["note: PR 1342 helper finished", "failure"])
    }

    @Test func aQuestionShowsWhileTheTurnRuns() {
        var script = Script()
        let model = script.model([Chat.created] + Chat.turn("t1", [Chat.note("t1")], Chat.runs("t1") + [
            Chat.says("t1", "Hm.", id: "p"),
            .questionAsked(questionId: "q", turnId: "t1", text: "Merge it?", choices: [], multiSelect: false, routedTo: .user,
                           reason: nil),
        ], ends: false))
        #expect(shown(model) == ["note: PR 1342 helper finished", "question", "working"])
    }

    @Test func activityShowsTheChatAsAnyOtherSession() {
        let bodies = Chat.quiet("t1") + Chat.turn("t2", [Chat.note("t2")], [Chat.says("t2", "It is merged.")])
            + Chat.turn("t3", [Chat.note("t3")], [Chat.says("t3", "Let me", id: "p")], ends: false)
        var agent = Script(), other = Script()
        let chat = agent.model([Chat.created] + bodies)
        let ordinary = other.model([created()] + bodies)
        #expect(ordinary.agent == nil)
        #expect(Transcript.collapsed(chat, activity: true) == Transcript.collapsed(ordinary))
        // An ordinary session shows everything, whatever the switch.
        #expect(Transcript.collapsed(ordinary, activity: false) == Transcript.collapsed(ordinary, activity: true))
        #expect(shown(ordinary) == ["raw: [herder] Your helper finished a turn.", "work", "agent: (quiet)",
                                    "raw: [herder] Your helper finished a turn.", "agent: It is merged.",
                                    "raw: [herder] Your helper finished a turn.", "agent: Let me", "working"])
        #expect(ordinary.lastMessage == "Let me")
    }

    @Test func queuedNotesAreListedOnlyWithTheActivity() {
        let queue = [QueuedPrompt(promptId: "1", text: "[herder] A note", images: 0, by: nil, agentMessage: Chat.message),
                     QueuedPrompt(promptId: "2", text: "Mine", images: 0, by: nil, agentMessage: nil)]
        var script = Script(), other = Script()
        let chat = script.model([Chat.created, .sessionStatusChanged(status: .needsLogin, retryAt: nil)])
        #expect(chat.listed(queue, activity: false).map(\.promptId) == ["2"])
        #expect(chat.listed(queue, activity: true) == queue)
        #expect(other.model([created()]).listed(queue, activity: false) == queue)
        // Held for a login, they are in the transcript.
        #expect(shown(chat, queue: queue) == ["held: Mine"])
        #expect(shown(chat, activity: true, queue: queue) == ["held: [herder] A note", "held: Mine"])
    }

    /// The latest events, shown while the journal before them loads, may open inside a turn.
    @Test func theLatestEventsAloneShowNothingQuiet() {
        var script = Script()
        let events = Chat.quiet("t1").map { script.event($0) }
            + Chat.turn("t2", [Chat.asks("t2", "Hello")], [Chat.says("t2", "Hi.")]).map { script.event($0) }
        for cut in 0...6 {
            let model = SessionModel(key: script.key, latest: Array(events[cut...]), ofAgent: true)
            #expect(shown(model) == ["me: Hello", "agent: Hi."], "cut at \(cut)")
        }
        #expect(shown(SessionModel(key: script.key, latest: Array(events[4...]), ofAgent: false)).first == "agent: (quiet)")
    }

    @Test func aQuietTurnNeitherMarksTheSessionDoneNorClearsItsMark() async throws {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            Issue.record("cannot open a fresh profile")
            return
        }
        fleet.isScrolling = { false }
        var script = Script()
        let key = script.key
        fleet.update([machine(key.hostId, name: "a", sessions: [key.sessionId])])
        /// Each event as an update of its own, or all in one.
        func receive(_ bodies: [EventBody], at once: Bool = false) async {
            let events = bodies.map { script.event($0) }
            for update in once ? [events] : events.map({ [$0] }) {
                #expect(await fleet.receive(SessionUpdate(events: update, streaming: []), for: key))
            }
        }
        fleet.applyForTesting(SessionUpdate(events: [script.event(Chat.created)], streaming: []), to: key)
        await receive([.sessionStatusChanged(status: .idle, retryAt: nil)])
        await receive(Chat.quiet("t1"))
        #expect(!fleet.done.contains(key))
        // An answer marks it, and the quiet turns after it leave the mark.
        await receive(Chat.turn("t2", [Chat.note("t2")], [Chat.says("t2", "It is merged.")]))
        #expect(fleet.done.contains(key))
        for body in Chat.quiet("t3") {
            await receive([body])
            #expect(fleet.done.contains(key), "after \(body)")
        }
        // The person's next turn clears it, and its end marks it again, though a quiet turn
        // follows before the session is idle.
        await receive(Chat.turn("t4", [Chat.asks("t4", "And the notes?")], [], ends: false))
        #expect(!fleet.done.contains(key))
        await receive([Chat.says("t4", "Ready."), .turnCompleted(turnId: "t4", usage: nil)] + Chat.quiet("t5").dropFirst())
        #expect(fleet.done.contains(key))
        // Opened, it is seen; a quiet turn that comes whole leaves it so.
        fleet.watch(key)
        fleet.unwatch(key)
        await receive(Chat.quiet("t6"), at: true)
        #expect(!fleet.done.contains(key))
    }

    /// What a round of a long agent's chat costs, as `TranscriptCostTests` measures any session's.
    @Test func aStreamingRoundOfALongChatIsCheap() {
        var script = Script()
        let output = String(repeating: "test store::journal::case ... ok\n", count: 40)
        var bodies = [Chat.created]
        for t in 1...300 {
            let turn = "t\(t)"
            var rest: [EventBody] = []
            for c in 1...4 {
                rest.append(.itemAdded(item: Chat.item(turn, "c\(c)", .toolCall(name: "Bash", input: #"{"command":"ls"}"#))))
                rest.append(.itemAdded(item: Chat.item(turn, "o\(c)", .toolResult(callId: "c\(c)", output: output, isError: false))))
            }
            rest.append(Chat.says(turn, t % 3 == 0 ? "(quiet)" : TranscriptCostTests.prose))
            bodies += Chat.turn(turn, [t % 3 == 2 ? Chat.asks(turn, "Go on.") : Chat.note(turn)], rest)
        }
        bodies += Chat.turn("live", [Chat.asks("live", "Go on.")], [], ends: false)
        var start = TranscriptCostTests.cpu()
        var model = script.model(bodies)
        let fold = TranscriptCostTests.cpu() - start
        let box = SessionBox(model)
        var apply: UInt64 = 0, collapse: UInt64 = 0
        for round in 1...50 {
            let text = String(repeating: "Streaming more words. ", count: round)
            start = TranscriptCostTests.cpu()
            model.apply(SessionUpdate(events: [], streaming: [Chat.item("live", "s", .assistantMessage(text: text))]))
            box.model = model
            apply += TranscriptCostTests.cpu() - start
            start = TranscriptCostTests.cpu()
            _ = box.transcript(queue: [])
            collapse += TranscriptCostTests.cpu() - start
        }
        print("herder-cost agent chat events=\(bodies.count) µs: fold=\(TranscriptCostTests.µs(fold, per: bodies.count)) an event, "
              + "apply=\(TranscriptCostTests.µs(apply, per: 50)) collapsed=\(TranscriptCostTests.µs(collapse, per: 50)) a round")
        #expect(Double(collapse) / 50 < 60_000_000)
    }
}
