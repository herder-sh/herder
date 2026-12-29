import AVFoundation
import Herder
import Observation
import SwiftUI
import UniformTypeIdentifiers

/// Talking to the person's agent (`docs/specs/personal-agent.md`, "Voice" of Decided in P39.20):
/// what is said is written down as it is said, sent two seconds after the person ends it unless
/// they take it back, and kept in the agent's draft when it cannot be sent. How it is started and
/// shown is the platform's: a system-wide key and a capsule on the Mac.
@MainActor
@Observable
final class AgentVoice {
    enum State: Equatable {
        /// Nothing shows.
        case idle
        case listening
        /// The last words are being written down.
        case finishing
        /// Sent, unless taken back; or on its way as the answer to the agent's question.
        case sent(answered: Bool)
        case takenBack, cancelled, silent
        /// What the agent answered.
        case answer(String)
        case problem(Problem)
        /// Whether herder should open at login, asked once.
        case askLogin
    }

    /// Why nothing was sent. The words said before, if any, are in the chat.
    enum Problem: Equatable {
        case microphoneRefused
        /// None, or another app has it: `Dictation`'s words for it.
        case microphone(String)
        case recognition(String)
        /// No agent runs.
        case away
        case notSent
        case noHub, off
        /// Said to the control, which keeps words in the chat (`AgentControl.sends`).
        case kept
    }

    /// The question of the agent's that what is said answers.
    struct Question: Equatable {
        let id: String
        let text: String
        let choices: [String]
    }

    /// The microphone's permission, and asking for it.
    struct Microphone {
        var status: @MainActor () -> AVAuthorizationStatus = { AVCaptureDevice.authorizationStatus(for: .audio) }
        var ask: @MainActor () async -> Void = { _ = await Dictation.systemAccess() }
    }

    /// What was said, until it is with the agent's machine or in the draft.
    private struct Said {
        let id = UUID()
        let words: String
        var images: [Herder.Image] = []
        let question: Question?
        let page: String?
    }

    /// A key held for less is a tap, which leaves herder listening until the next.
    static let tap = Duration.milliseconds(350)
    static let undoTime = Duration.seconds(2)
    /// Far longer than anybody talks to it: by then they went away with herder listening.
    static let longest = Duration.seconds(300)
    /// How long the words wait for a dropped image, which an app may be slow to give or never does.
    static let readingTime = Duration.seconds(5)
    static let noteTime = Duration.seconds(2)
    static let answerTime = Duration.seconds(8)
    /// It is asked once, so it waits longer.
    static let loginTime = Duration.seconds(20)
    static let shared = AgentVoice()

    private(set) var state = State.idle {
        didSet {
            // What went from under the pointer may never tell that the pointer left it.
            if state == .idle { hovered = false }
            if state != oldValue { changed?(state) }
        }
    }
    /// Listening goes on without the key held; the next tap ends it.
    private(set) var tapped = false
    /// The question on show as the person speaks.
    private(set) var question: Question?
    /// The herder page the words name, which the person can take off.
    private(set) var page: String?
    /// The images that go with the words, in the order they were added.
    private(set) var images: [Herder.Image] = []
    /// Why the last one added cannot go.
    private(set) var refused: String?
    let dictation: Dictation
    /// The pointer is on what shows, which then stays.
    var hovered = false

    @ObservationIgnored var fleet: Fleet?
    @ObservationIgnored var drafts = PromptDrafts.shared
    @ObservationIgnored var microphone = Microphone()
    /// The page of herder's window, by name.
    @ObservationIgnored var pageBehind: String?
    /// Whether herder is the app in front, whose page the words then name.
    @ObservationIgnored var inFront: @MainActor () -> Bool = {
        #if os(macOS)
        NSApp.isActive
        #else
        true
        #endif
    }
    /// Stops the dictation of the composer that dictates; whether one did.
    @ObservationIgnored var stopComposer: @MainActor () -> Bool = { AppCommands.shared.stopDictating() }
    /// Whether to ask about opening at login; it is asked once.
    @ObservationIgnored var asksLogin: @MainActor () -> Bool = { false }
    /// Told of each state as it comes, for what is no view.
    @ObservationIgnored var changed: ((State) -> Void)?
    /// Sends a command about the agent's session to the machine that runs it.
    @ObservationIgnored var post: @MainActor (Fleet, CommandBody, SessionKey) async throws -> Void = { fleet, command, key in
        // Out of reach the client would hold it, for however long, with the person told nothing.
        let host = fleet.origin(of: key).hostId
        guard fleet.machines.contains(where: { $0.hostId == host && $0.connection == .connected }) else {
            throw HerderError.Local(detail: "the agent’s machine is out of reach")
        }
        try await fleet.deliver(command, about: key)
    }
    /// Told once the agent's machine has a message.
    @ObservationIgnored var arrived: (() -> Void)?
    /// Started from outside herder, by whoever holds the iPhone, locked or not (`AgentControl`):
    /// what is said never answers a question, and says where it was spoken.
    @ObservationIgnored let outside: Bool
    /// Whether words said from outside are sent, not only kept in the chat.
    @ObservationIgnored var sendsOutside: @MainActor () -> Bool = { true }
    @ObservationIgnored private let undoTime: Duration
    @ObservationIgnored private let longest: Duration
    @ObservationIgnored private let clock = ContinuousClock()

    @ObservationIgnored private var pressed: ContinuousClock.Instant?
    /// The recording under way, so that a late end of an earlier one changes nothing.
    @ObservationIgnored private var recording: UUID?
    private var heard = ""
    /// How many drops are still being read, which the words wait for.
    @ObservationIgnored private var reading = 0
    /// The recording under way ran for `longest`, or a drop took too long to read: what it heard
    /// is kept, not sent.
    @ObservationIgnored private var tooLong = false
    /// What `keepAll` kept of the recording under way, before all of it was written down.
    @ObservationIgnored private var early: String?
    /// What the person was at when herder left the screen, with the recording under way.
    private enum Left { case talking, sending }
    @ObservationIgnored private var left: Left?
    /// Why nobody sees what shows: herder is off the screen, or a sheet is over the card.
    enum Unseen { case offScreen, covered }
    @ObservationIgnored private var unseen: Set<Unseen> = []
    /// For words said from outside: whether herder is on the screen all the same (`screen`).
    @ObservationIgnored private var onScreen = false
    @ObservationIgnored private var withKey = false
    /// Sent once the two seconds are over.
    @ObservationIgnored private var waiting: Said?
    @ObservationIgnored private var undoing: Task<Void, Never>?
    /// On the way to the agent's machine, which has not taken them yet.
    @ObservationIgnored private var underway: [Said] = []
    /// Those of them that are in the draft meanwhile, where they stay only if they do not go.
    @ObservationIgnored private var drafted: Set<UUID> = []
    @ObservationIgnored private var delivering: [UUID: Task<Void, Never>] = [:]
    @ObservationIgnored private var leaving: Task<Void, Never>?
    @ObservationIgnored private var answering: Task<Void, Never>?
    #if os(iOS)
    @ObservationIgnored private var awake = UIBackgroundTaskIdentifier.invalid
    #endif

    init(dictation: Dictation = Dictation(), undoTime: Duration = AgentVoice.undoTime,
         longest: Duration = AgentVoice.longest, outside: Bool = false) {
        self.dictation = dictation
        self.outside = outside
        self.undoTime = undoTime
        self.longest = longest
    }

    /// Whether the person is talking, or their words are still being written down.
    var hears: Bool { state == .listening || state == .finishing }

    /// Whether what was said can still be taken back.
    var canUndo: Bool {
        if case .sent = state { waiting != nil } else { false }
    }

    // MARK: The key

    /// The key went down: it starts listening, or ends what a tap started. While a composer
    /// dictates it only stops that, whose words stay there.
    func press() {
        pressed = nil
        if stopComposer() { return }
        switch state {
        case .finishing: return
        case .listening: finish()
        default:
            // A composer's words are still being written down, which listening would end.
            guard !Dictation.isActive else { return }
            withKey = true
            pressed = clock.now
            listen()
        }
    }

    /// The key came up: held, that ends the words; tapped, herder goes on listening.
    func release() {
        guard let pressed else { return }
        self.pressed = nil
        guard state == .listening else { return }
        if clock.now - pressed < Self.tap { tapped = true } else { finish() }
    }

    /// Starts listening, or ends it, without the key: the microphone in the agent's line.
    func toggle() {
        withKey = false
        switch state {
        case .listening: finish()
        case .finishing: break
        default:
            guard !stopComposer(), !Dictation.isActive else { return }
            listen()
            tapped = true
        }
    }

    /// Starts listening, as an action from outside herder asks; already listening, it goes on.
    func start() {
        if state != .listening { toggle() }
    }

    // MARK: Listening

    private func listen() {
        // Said before the two seconds are over: they are meant to go.
        if let said = takeWaiting() { deliver(said) }
        leaving?.cancel()
        guard let fleet else { return show(.problem(.noHub)) }
        // Just launched for the control, herder may not have reached the hub yet.
        if fleet.lists.agent == nil, !(outside && fleet.agentHub == nil) {
            guard fleet.agentHub != nil else { return show(.problem(.noHub)) }
            if fleet.personalAgent?.enabled == false { return show(.problem(.off)) }
        }
        switch microphone.status() {
        case .authorized: break
        case .notDetermined:
            // The system's question comes first; nothing is recorded before its answer.
            state = .idle
            Task { [microphone] in await microphone.ask() }
            return
        default: return show(.problem(.microphoneRefused))
        }
        question = outside ? nil : Self.question(of: fleet)
        page = !outside && inFront() ? pageBehind : nil
        images = []
        refused = nil
        reading = 0
        tapped = false
        let id = UUID()
        recording = id
        tooLong = false
        left = nil
        state = .listening
        let choice = Speech.chosen()
        heard = ""
        early = nil
        let job = dictation.start(language: choice.language, engine: choice.engine, preferred: choice.preferred,
                                  whisperModel: choice.model, opensFirst: true) { [weak self] in self?.heard = $0 }
        Task { [weak self] in
            await job?.value
            await self?.read(id)
            self?.ended(id)
        }
        Task { [weak self, longest] in
            try? await Task.sleep(for: longest)
            guard let self, recording == id, state == .listening else { return }
            tooLong = true
            finish()
        }
    }

    /// Ends the words and sends them.
    func finish() {
        guard state == .listening else { return }
        state = .finishing
        dictation.stop()
    }

    /// Ends the words and keeps them in the chat, unsent.
    func finishKeeping() {
        guard state == .listening else { return }
        left = .talking
        finish()
    }

    /// Escape: nothing is sent or kept.
    func cancel() {
        guard state == .listening || state == .finishing else { return }
        recording = nil
        if let early { drafts.remove(early, from: PromptDrafts.agentKey) }
        early = nil
        images = []
        dictation.cancel()
        show(.cancelled)
    }

    /// What was said so far: all of it once it is written down, else the preview.
    var words: String { heard.isEmpty ? dictation.partial : heard }

    /// Waits for what was dropped during the recording `id`.
    private func read(_ id: UUID) async {
        let end = clock.now + Self.readingTime
        while recording == id, reading > 0 {
            guard clock.now < end else {
                tooLong = true
                return
            }
            try? await Task.sleep(for: .milliseconds(50))
        }
    }

    func dropPage() { page = nil }

    /// Listening goes on once the key comes up, as after a tap: the person picks an image.
    func goOn() {
        guard state == .listening else { return }
        pressed = nil
        tapped = true
    }

    // MARK: Images

    /// Adds the images that fit to what is being said; `refused` says why others do not.
    func add(_ added: [Herder.Image], refused: String? = nil) {
        guard hears, !outside else { return }
        let fitting = ImageAttachment.fitting(added, carried: images.reduce(0) { $0 + $1.data.count })
        images += fitting.images
        self.refused = fitting.refused ?? refused
    }

    /// Adds image files, picked or dropped.
    func add(_ urls: [URL]) {
        var added: [Herder.Image] = []
        var refused: String?
        for url in urls {
            guard UTType(filenameExtension: url.pathExtension)?.conforms(to: .image) == true else {
                refused = "Only images go with what you say. Add other files in the chat."
                continue
            }
            do { added.append(try ImageAttachment.make(Data(contentsOf: url))) } catch { refused = error.localizedDescription }
        }
        add(added, refused: refused)
    }

    /// Adds what was dropped, once it is read.
    func add(_ providers: [NSItemProvider]) {
        guard let id = recording, !outside else { return }
        reading += 1
        Task { [weak self] in
            let urls = await FileAttachment.urls(providers)
            let images = urls.isEmpty ? await ImageAttachment.load(providers) : []
            guard let self, recording == id else { return }
            reading -= 1
            if urls.isEmpty {
                add(images, refused: images.isEmpty ? "That image cannot be sent." : nil)
            } else {
                add(urls)
            }
        }
    }

    func removeImage(_ index: Int) {
        guard images.indices.contains(index) else { return }
        images.remove(at: index)
        refused = nil
    }

    private func ended(_ id: UUID) {
        guard recording == id else { return }
        recording = nil
        let finished = state == .finishing && !tooLong && left != .talking
        // What the preview had, when the recording ended without its words.
        let words = heard.isEmpty ? dictation.lastPartial : heard
        switch dictation.failure {
        case .access: show(.problem(.microphoneRefused))
        case .microphone:
            keepHeard(words)
            show(.problem(.microphone(dictation.error ?? "")))
        case .recognition:
            keepHeard(words)
            show(.problem(.recognition(dictation.error ?? "")))
        case .silence where words.isEmpty && images.isEmpty: show(.silent)
        case .silence, nil:
            // Images go without a word too.
            if !heard.isEmpty || words.isEmpty && !images.isEmpty, finished {
                let said = Said(words: heard, images: images, question: question, page: page)
                images = []
                send(said, now: left == .sending)
            } else if words.isEmpty, images.isEmpty {
                show(.silent)
            } else {
                // The recording ended while the person still talked, as when headphones come or go
                // or another dictation starts; or its words came to nothing at the end.
                keepHeard(words)
                show(.problem(.notSent))
            }
        }
    }

    // MARK: Sending

    /// Sends `said` once it can no longer be taken back; `now` when nobody is there to.
    private func send(_ said: Said, now: Bool) {
        if outside, !sendsOutside() {
            keep(said)
            return show(.problem(.kept))
        }
        guard let fleet, fleet.lists.agent != nil else {
            keep(said)
            return show(.problem(.away))
        }
        leaving?.cancel()
        if now {
            state = .idle
            return deliver(said)
        }
        waiting = said
        state = .sent(answered: said.question.map { Self.asks($0, in: fleet) } ?? false)
        undoing = Task { [weak self, undoTime] in
            guard (try? await Task.sleep(for: undoTime)) != nil, let self, let said = self.takeWaiting() else { return }
            state = .idle
            deliver(said)
        }
    }

    /// Takes back what was said while it still waits.
    func undo() {
        guard takeWaiting() != nil else { return }
        show(.takenBack)
    }

    private func takeWaiting() -> Said? {
        undoing?.cancel()
        undoing = nil
        defer { waiting = nil }
        return waiting
    }

    private func deliver(_ said: Said) {
        underway.append(said)
        // The control works with herder off the screen, mostly.
        if outside ? !onScreen : unseen.contains(.offScreen) { draftUnderway() }
        let withKey = withKey
        delivering[said.id] = Task { [weak self] in
            guard let self else { return }
            let sent = await arrives(said)
            delivering[said.id] = nil
            // `keepAll` gave them up as unsent meanwhile, which showed.
            let kept = !underway.contains { $0.id == said.id }
            underway.removeAll { $0.id == said.id }
            let drafted = drafted.remove(said.id) != nil
            if sent, !kept { arrived?() }
            if sent, drafted {
                drafts.remove(said.words, from: PromptDrafts.agentKey)
            } else if !sent {
                if !drafted { keep(said) }
                let away = fleet?.lists.agent == nil
                // Listening anew by then: the chat has the words, and says so on its own.
                // So does the Live Activity of words that were kept.
                if recording == nil, waiting == nil, !(outside && kept) { show(.problem(away ? .away : .notSent)) }
            } else if withKey, state == .idle, asksLogin() {
                show(.askLogin)
            }
        }
    }

    /// Whether the agent's machine took `said`: as the answer to the question shown while it was
    /// said, if that still waits, else as a message.
    private func arrives(_ said: Said) async -> Bool {
        guard let fleet, let agent = fleet.lists.agent?.key else { return false }
        let session = fleet.session(agent)
        let before = session?.loaded == true ? session?.agent?.answers ?? 0 : nil
        do {
            if let question = said.question, Self.asks(question, in: fleet) {
                do {
                    // Only an answer in words takes images.
                    let words = said.images.isEmpty ? Self.answer(said.words, to: question) : .text(text: Self.text(of: said))
                    let answer = HeldAnswer(questionId: question.id, answer: words, images: said.images)
                    try await post(fleet, answer.command(agent), agent)
                    follow(agent, after: before)
                    return true
                } catch HerderError.Rejected(let info) where info.code == .conflict {
                    // Answered meanwhile: on to the message.
                }
            }
            let text = outside ? Self.spokenOutside(said.words) : AgentPage.adding(said.page, to: Self.text(of: said))
            try await post(fleet, .sendPrompt(sessionId: agent.sessionId, text: text, images: said.images, files: []), agent)
            // From outside herder nothing shows of the chat.
            if !outside { follow(agent, after: before) }
            return true
        } catch {
            return false
        }
    }

    /// `words` as sent to the agent when they were said to the control, so that it can be careful
    /// with them: anybody who holds the iPhone can speak them.
    static func spokenOutside(_ words: String) -> String {
        words + "\n\n(Spoken to herder’s control on the iPhone, which works while it is locked)"
    }

    /// The words as a composer would send them, each image marked.
    private static func text(of said: Said) -> String { PromptText.marking(said.words, images: said.images.count) }

    private func keep(_ said: Said) { keep(said.words, said.images) }

    private func keep(_ words: String, _ images: [Herder.Image] = []) {
        if !words.isEmpty || !images.isEmpty { drafts.append(words, images: images, to: PromptDrafts.agentKey) }
    }

    /// Keeps the `words` of the recording that ended, in place of what was kept of it before.
    private func keepHeard(_ words: String) {
        defer {
            early = nil
            images = []
        }
        if words.isEmpty || words == early { return keep("", images) }
        drafts.append(words, images: images, to: PromptDrafts.agentKey, instead: early ?? "")
    }

    /// Puts what is on its way in the draft until it has arrived.
    private func draftUnderway() {
        for said in underway where drafted.insert(said.id).inserted { keep(said) }
    }

    /// Takes what is still on its way out of the draft, whose composer the person would send again.
    private func undraftUnderway() {
        for said in underway.reversed() where drafted.remove(said.id) != nil {
            drafts.remove(said.words, from: PromptDrafts.agentKey)
        }
    }

    /// herder came on the screen or left it while words are said from outside, which goes on
    /// either way: only on the screen can the person send what the draft has.
    func screen(shows: Bool) {
        onScreen = shows
        if shows { undraftUnderway() } else { draftUnderway() }
    }

    /// herder quits, or iOS puts it to sleep: what is not with the agent's machine goes to the
    /// draft, and nothing goes out later that is not on its way already. A recording still being
    /// written down is kept as far as it is, and whole, but not sent, if herder lives on to finish it.
    func keepAll() {
        if let said = takeWaiting() { keep(said) }
        draftUnderway()
        for task in delivering.values { task.cancel() }
        delivering = [:]
        // The control has said how they ended, and is free for the next.
        if outside { underway = [] }
        if recording != nil, early == nil {
            left = .talking
            early = words
            // Only the Mac has images, which is quitting: nothing of this recording is kept again.
            keep(words, images)
            images = []
        }
    }

    /// herder leaves the screen. What is being said ends there and is kept, not sent; what was sent
    /// goes at once, with nobody there to take it back. Whether any of it is still on its way.
    func leaves(_ why: Unseen = .offScreen) -> Bool {
        unseen.insert(why)
        if recording != nil, left == nil {
            left = state == .finishing ? .sending : .talking
            finish()
        }
        if let said = takeWaiting() {
            state = .idle
            deliver(said)
        }
        // The person can end herder from here, which it is not told of.
        if why == .offScreen { draftUnderway() }
        return pending
    }

    /// herder is on the screen again: what came meanwhile shows for its whole time.
    func returns(_ why: Unseen = .offScreen) {
        guard unseen.remove(why) != nil else { return }
        if why == .offScreen { undraftUnderway() }
        guard unseen.isEmpty else { return }
        if Self.tells(state) { show(state) }
    }

    /// Whether `state` says what the person has to know, and so waits for them.
    private static func tells(_ state: State) -> Bool {
        switch state {
        case .problem, .answer: true
        default: false
        }
    }

    /// Whether words are still being written down or on their way.
    var pending: Bool { recording != nil || !underway.isEmpty }

    #if os(iOS)
    /// Leaves the screen, then lets the client sleep: at once, or when the words that are on their
    /// way have arrived, for which iOS gives the app a moment more.
    func background(then suspend: @escaping @MainActor () -> Void) {
        guard leaves() else { return suspend() }
        guard awake == .invalid else { return }
        awake = UIApplication.shared.beginBackgroundTask(withName: "agent-voice") { [weak self] in
            // iOS calls it on the main thread, and ends the app unless the task ends now.
            MainActor.assumeIsolated {
                self?.keepAll()
                if UIApplication.shared.applicationState == .background { suspend() }
                self?.endBackground()
            }
        }
        guard awake != .invalid else {
            // iOS gives no time.
            keepAll()
            return suspend()
        }
        Task {
            while pending, (try? await Task.sleep(for: .milliseconds(100))) != nil {}
            // Unless iOS ended the wait, and with it this.
            guard awake != .invalid else { return }
            if UIApplication.shared.applicationState == .background { suspend() }
            endBackground()
        }
    }

    private func endBackground() {
        guard awake != .invalid else { return }
        UIApplication.shared.endBackgroundTask(awake)
        awake = .invalid
    }
    #endif

    // MARK: Questions

    /// The agent's own question when it is its only one, which is then answered by voice. Never
    /// an approval, nor a helper's question.
    static func question(of fleet: Fleet) -> Question? {
        guard let agent = fleet.lists.agent?.key, let asked = fleet.session(agent)?.questions, asked.count == 1,
              let only = asked.first, only.routedTo == .user, case .question(let text, let choices, _) = only.kind else { return nil }
        return Question(id: only.id, text: text, choices: choices)
    }

    private static func asks(_ question: Question, in fleet: Fleet) -> Bool {
        Self.question(of: fleet)?.id == question.id
    }

    /// A choice said by its name, else the person's own words.
    static func answer(_ words: String, to question: Question) -> Answer {
        func plain(_ text: String) -> String {
            text.folding(options: [.caseInsensitive, .diacriticInsensitive], locale: .current)
                .filter { $0.isLetter || $0.isNumber || $0.isWhitespace }
                .split(whereSeparator: \.isWhitespace).joined(separator: " ")
        }
        let said = plain(words)
        let named = question.choices.indices.filter { !said.isEmpty && plain(question.choices[$0]) == said }
        return named.count == 1 ? .choice(index: UInt32(named[0])) : .text(text: words)
    }

    // MARK: What shows

    /// Shows the agent's answer once a turn has ended with one. `before` is how many there were,
    /// `nil` while the session's journal has not loaded, whose answers are all old.
    private func follow(_ agent: SessionKey, after before: Int?) {
        answering?.cancel()
        answering = Task { [weak self] in
            var before = before
            // The person has gone on to other things after ten minutes.
            for _ in 0..<1200 {
                guard (try? await Task.sleep(for: .milliseconds(500))) != nil, let self, let fleet = self.fleet else { return }
                guard let session = fleet.session(agent), session.loaded else { continue }
                let answers = session.agent?.answers ?? 0
                guard let known = before else {
                    before = answers
                    continue
                }
                guard self.state == .idle, answers > known, let said = session.lastMessage else { continue }
                return show(.answer(said))
            }
        }
    }

    /// Shows `next` for its time, longer while the pointer is on it or nobody sees it.
    private func show(_ next: State) {
        state = next
        leaving?.cancel()
        let time: Duration = switch next {
        case .takenBack, .cancelled, .silent: Self.noteTime
        case .askLogin: Self.loginTime
        default: Self.answerTime
        }
        leaving = Task { [weak self] in
            guard (try? await Task.sleep(for: time)) != nil else { return }
            while self?.stays(next) == true {
                guard (try? await Task.sleep(for: .milliseconds(500))) != nil else { return }
            }
            guard let self, self.state == next else { return }
            self.state = .idle
        }
    }

    private func stays(_ state: State) -> Bool { hovered || !unseen.isEmpty && Self.tells(state) }

    /// A button of what shows was used, or the question answered.
    func dismiss() {
        switch state {
        case .listening, .finishing, .sent: break
        default:
            leaving?.cancel()
            state = .idle
        }
    }

    /// The first lines of an answer or a question, without their Markdown marks.
    static func brief(_ answer: String) -> String {
        answer.split(whereSeparator: \.isNewline).map { AgentLine.plain(String($0)) }
            .filter { !$0.isEmpty }.prefix(3).joined(separator: "\n")
    }

    /// Shows `state` as it is, for a screenshot.
    func setForTesting(_ state: State, question: Question? = nil, page: String? = nil, tapped: Bool = false, undo: Bool = false,
                       images: [Herder.Image] = [], refused: String? = nil) {
        self.images = images
        self.refused = refused
        self.question = question
        self.page = page
        self.tapped = tapped
        if undo { waiting = Said(words: "", question: nil, page: nil) }
        self.state = state
    }
}

extension AgentVoice {
    /// The speech recognition chosen for dictation, which talking to the agent follows and never
    /// needs: with nothing chosen, or a Whisper model that is not on this device, it is Apple's.
    struct Speech: Equatable {
        var engine = Dictation.Engine.apple
        var language: String?
        var preferred: Set<String> = []
        var model = ComposerWhisper.Model.turbo

        @MainActor static func chosen(_ defaults: UserDefaults = .standard,
                           installed: @MainActor (ComposerWhisper.Model) -> Bool = ComposerWhisper.installed) -> Speech {
            let engine = defaults.string(forKey: Dictation.Engine.preferenceKey).flatMap { Dictation.Engine(rawValue: $0) } ?? .apple
            let model = defaults.string(forKey: ComposerWhisper.Model.preferenceKey).flatMap { ComposerWhisper.Model(rawValue: $0) } ?? .turbo
            // The languages were chosen from Whisper's, not all of which Apple's has.
            if engine == .whisper, !installed(model) { return Speech() }
            let preferred = Set((defaults.string(forKey: Dictation.Engine.languagePreferenceKey) ?? "")
                .split(separator: ",").map(String.init)).intersection(Dictation.languages)
            let language = defaults.string(forKey: engine == .apple ? "appleDictationLanguage" : "dictationLanguage") ?? ""
            let allowed = !language.isEmpty && (preferred.isEmpty || preferred.contains(language))
            return Speech(engine: engine, language: allowed ? language : nil, preferred: preferred, model: model)
        }
    }
}

extension AgentVoice.Problem {
    /// The headline, and what helps under it.
    func text(name: String, inApp: Bool) -> (title: String, detail: String?) {
        switch self {
        case .microphoneRefused: ("herder can’t use the microphone", "Allow it once in \(inApp ? "Settings" : "System Settings"), or type to \(name).")
        case .microphone(let why): (why, nil)
        case .recognition(let why): ("Speech recognition failed", why)
        case .away: ("\(name) isn’t running. Your words are kept in the chat.", nil)
        case .notSent: ("Not sent. Your words are kept in the chat.", nil)
        case .noHub: ("Your agent needs a hub.", nil)
        case .kept: ("Kept in the chat. Nothing was sent.", "Open herder to send it to \(name).")
        case .off: ("Your agent is off. A hub’s owner turns it on in Integrations.", nil)
        }
    }
}
