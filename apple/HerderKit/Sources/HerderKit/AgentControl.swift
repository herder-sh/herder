import AgentActivity
import Foundation
import Herder

/// Talking to the person's agent from the control in Control Centre, on the Lock Screen and on
/// the Action button (`docs/specs/personal-agent.md`, "Without opening herder" of Decided in
/// P39.20): it records without opening herder, also on a locked iPhone, while a Live Activity
/// shows what goes on. Listening, taking back, sending and keeping words are `AgentVoice`'s, one
/// of its own, which leaving the app does not end.
///
/// Whoever holds the iPhone can use it. So it only ever sends a message: it answers no question
/// and no approval, opens nothing, and shows nothing of the chat, the answer neither.
@MainActor
public final class AgentControl {
    public static let shared = AgentControl()

    /// Whether what is said to the control is sent without opening herder. Off, it is recorded all
    /// the same, and waits in the agent's chat for the person to send it. The setting is on this
    /// device, and nothing else turns it on or off.
    static let sendsKey = "agentControlSends"
    /// What it is until the person chooses: change it here alone.
    nonisolated static let sendsByDefault = true
    static var sends: Bool { UserDefaults.standard.object(forKey: sendsKey) as? Bool ?? sendsByDefault }

    /// Why the control cannot record here. herder, once open, can, or says what to do.
    public enum NeedsApp: Error, Equatable {
        /// The person has not allowed the microphone, which iOS asks only in the app.
        case microphone
        /// iOS lets nothing record in the background that no Live Activity shows, and the person
        /// turned herder's off, or iOS refused it.
        case activity
        /// iOS did not let the microphone open.
        case audio
        /// herder's own files cannot be read, as before the first unlock after a restart.
        case profile
        /// herder listens to something else already.
        case listening
    }

    let voice: AgentVoice
    private let phone: any AgentControlPhone
    private let clock = ContinuousClock()
    private var starting = false
    private var following: Task<Void, Never>?
    /// How many messages the client has that their machine has not answered for: it holds them
    /// through a lost connection, and nothing takes them back from it.
    private var handed = 0
    /// iOS's time ended while the last words were being written down.
    private var cutOff = false
    /// With no window herder follows nothing, and its client sleeps in the background.
    var wake: @MainActor (Fleet) -> Void = {
        $0.keepFollowing()
        $0.wake()
    }
    /// Waits for the machine that runs the agent; whether it is there.
    var reaches: @MainActor (HostId, Fleet) async -> Bool = AgentControl.reaches
    var deliver: @MainActor (Fleet, CommandBody, SessionKey) async throws -> Void = { try await $0.deliver($1, about: $2) }

    #if os(iOS)
    private convenience init() { self.init(phone: IPhone()) }
    #else
    private convenience init() { self.init(phone: NoPhone()) }
    #endif

    init(phone: any AgentControlPhone, dictation: Dictation? = nil, undoTime: Duration = AgentVoice.undoTime) {
        self.phone = phone
        voice = AgentVoice(dictation: dictation ?? Dictation(capture: { try phone.record($0) }), undoTime: undoTime, outside: true)
        voice.sendsOutside = { Self.sends }
        voice.arrived = { [weak self] in self?.arrived() }
        voice.post = { [weak self] in try await self?.post($1, about: $2, in: $0) }
        voice.changed = { [weak self] in self?.changed(to: $0) }
    }

    private func post(_ command: CommandBody, about key: SessionKey, in fleet: Fleet) async throws {
        // The app may have slept until now: its connections take a moment.
        guard await reaches(fleet.origin(of: key).hostId, fleet) else {
            throw HerderError.Local(detail: "the agent’s machine is out of reach")
        }
        // Kept in the chat meanwhile, as unsent.
        try Task.checkCancellation()
        handed += 1
        defer { handed -= 1 }
        try await deliver(fleet, command, key)
    }

    /// herder runs, with or without a window: what an earlier run left on show goes.
    func start(_ fleet: Fleet) {
        guard voice.fleet == nil else { return }
        voice.fleet = fleet
        phone.start { [weak self] in self?.voice.keepAll() }
    }

    /// The control was pressed: starts listening, ends it, or takes back what was just sent. A
    /// Live Activity's buttons do nothing on a locked iPhone before Face ID or the passcode, so
    /// the control does all three.
    public func press() async throws {
        guard !starting else { return }
        if voice.state == .listening { return voice.finish() }
        if voice.state == .finishing, !cutOff { return }
        if voice.canUndo { return voice.undo() }
        // One message at a time: what shows of the next would be taken for this one, as when the
        // person means to take it back and is too late.
        if voice.state == .idle, voice.pending { return phone.update(Self.late(name: name)) }
        starting = true
        defer { starting = false }
        if voice.state == .finishing {
            // iOS froze herder over the last words, which it now has the time to write down.
            phone.stayAwake { [weak self] in self?.outOfTime() }
            // Eight seconds of its own time, which a freeze does not use up.
            for _ in 0..<160 where voice.state == .finishing { try? await Task.sleep(for: .milliseconds(50)) }
            guard voice.state != .finishing else { throw NeedsApp.audio }
        }
        guard let fleet = voice.fleet else { throw NeedsApp.profile }
        guard !Dictation.isActive else { throw NeedsApp.listening }
        guard voice.microphone.status() == .authorized else { throw NeedsApp.microphone }
        guard phone.showsActivities else { throw NeedsApp.activity }
        wake(fleet)
        // The session first, which records nothing yet: iOS refuses it to an app in the background
        // once a Live Activity has begun. The microphone last: it may open only while one shows.
        do { try phone.openSession() } catch { throw NeedsApp.audio }
        let agent = fleet.lists.agent?.key
        do {
            try phone.show(Self.shown(.listening, voice: voice, name: name), name: name,
                           link: agent.flatMap { URL(string: ShortcutActions.link($0)) })
        } catch {
            phone.closeSession()
            throw NeedsApp.activity
        }
        voice.start()
        // The action may end only once the microphone is open, or iOS puts herder to sleep.
        while voice.state == .listening, !phone.records {
            try? await Task.sleep(for: .milliseconds(20))
        }
        if phone.records { return follow() }
        phone.closeSession()
        if case .problem(.microphone) = voice.state { throw NeedsApp.audio }
    }

    /// The Live Activity's Send.
    public func send() { voice.finish() }

    /// The Live Activity's Undo.
    public func undo() { voice.undo() }

    /// Whether it records, or has words that are not with the agent's machine yet.
    var busy: Bool { voice.hears || voice.canUndo || voice.pending }

    private var name: String { voice.fleet?.agentName ?? "your agent" }

    // MARK: Listening

    /// Shows the words as they come, and ends the recording once the person has stopped.
    private func follow() {
        following?.cancel()
        following = Task { [weak self, clock] in
            var end = SpeechEnd(), words = ""
            let began = clock.now
            while (try? await Task.sleep(for: .milliseconds(50))) != nil, let self, voice.state == .listening {
                // A call or another app took the microphone: what was said may be half of it.
                guard voice.dictation.listening else { return voice.finishKeeping() }
                let said = voice.dictation.partial
                if said != words {
                    words = said
                    phone.update(Self.shown(.listening, voice: voice, name: name))
                }
                let level = voice.dictation.waveform.last
                switch end.hears(level, words: said, at: (clock.now - began) / .seconds(1)) {
                case .stopped: voice.finish()
                case .tooLong: voice.finishKeeping()
                case nil: break
                }
            }
        }
    }

    /// Whether the machine `host` is connected, within the time iOS leaves for it.
    private static func reaches(_ host: HostId, _ fleet: Fleet) async -> Bool {
        func connected() -> Bool { fleet.machines.contains { $0.hostId == host && $0.connection == .connected } }
        // Asleep, the client keeps no connection up, whatever it last said of one.
        if fleet.asleep || !connected() { fleet.wake() }
        let deadline = ContinuousClock.now + .seconds(12)
        while !connected(), ContinuousClock.now < deadline, (try? await Task.sleep(for: .milliseconds(100))) != nil {
            // Leaving the app, or a notification's Reply, puts the client to sleep.
            if fleet.asleep { fleet.wake() }
        }
        return connected()
    }

    // MARK: What shows

    private func changed(to state: AgentVoice.State) {
        switch state {
        case .listening: break
        case .finishing:
            cutOff = false
            // The microphone kept herder awake; from here iOS gives it about half a minute.
            phone.stayAwake { [weak self] in self?.outOfTime() }
            phone.update(Self.shown(state, voice: voice, name: name))
        // Idle, they are on their way, or what showed has had its time and is gone.
        case .sent, .idle: phone.update(Self.shown(state, voice: voice, name: name))
        case .takenBack, .cancelled, .silent, .problem, .askLogin, .answer:
            finish(Self.shown(state, voice: voice, name: name))
        }
    }

    /// The agent's machine has the message, whose answer is the hub's to tell of.
    private func arrived() {
        // Unless the person talks again, which shows instead.
        if voice.state == .idle { finish(Self.arrived(name: name)) }
    }

    private func finish(_ last: AgentActivityState) {
        phone.end(last)
        phone.sleep(voice.fleet)
    }

    /// iOS puts herder to sleep now: words not on their machine are kept.
    private func outOfTime() {
        let last = if voice.state == .finishing {
            Self.unfinished
        } else if handed > 0, voice.pending {
            Self.unsure(name: name)
        } else if voice.pending || voice.canUndo {
            Self.shown(.problem(.notSent), voice: voice, name: name)
        } else {
            Self.arrived(name: name)
        }
        cutOff = voice.state == .finishing
        voice.keepAll()
        finish(last)
    }

    /// What the Live Activity says in `state`. Of the agent it names nothing but its name.
    static func shown(_ state: AgentVoice.State, voice: AgentVoice, name: String) -> AgentActivityState {
        let words = voice.dictation.partial
        switch state {
        case .listening:
            return AgentActivityState(.listening, "Listening", text: words.isEmpty ? "Say it…" : words,
                                      hint: "Ends when you stop talking.", action: .send)
        case .finishing: return AgentActivityState(.working, "Finishing…")
        case .sent:
            return AgentActivityState(.working, "Sent to \(name)", hint: "Press the control again to take it back.", action: .undo)
        case .idle: return AgentActivityState(.working, "On its way to \(name)")
        case .takenBack: return AgentActivityState(.ended, "Taken back. Nothing was sent.")
        case .cancelled, .askLogin, .answer: return AgentActivityState(.ended, "Cancelled. Nothing was sent.")
        case .silent: return AgentActivityState(.ended, "No speech heard. Nothing was sent.")
        case .problem(let problem):
            let text = problem.text(name: name, inApp: true)
            return AgentActivityState(problem == .kept ? .ended : .failed, text.title, hint: text.detail)
        }
    }

    /// iOS ended herder's time before the last words were written down.
    static let unfinished = AgentActivityState(.failed, "Not sent", hint: "Open herder to write down the rest. Your words go to the chat.")

    /// It ended before the machine said that it has the words, which may still get there.
    static func unsure(name: String) -> AgentActivityState {
        AgentActivityState(.failed, "\(name) may not have your words", hint: "The connection was lost. They are kept in the chat too.")
    }

    /// The control was pressed too late to take the words back.
    static func late(name: String) -> AgentActivityState {
        AgentActivityState(.working, "On its way to \(name)", hint: "Too late to take it back.")
    }

    /// The agent's machine has the message.
    static func arrived(name: String) -> AgentActivityState {
        AgentActivityState(.ended, "Sent to \(name)", hint: "Its answer will be in the chat.")
    }
}

/// What the control needs of the iPhone, apart from its microphone and recognition.
@MainActor
protocol AgentControlPhone: AnyObject {
    /// Ends what an earlier run left on show, and calls `quits` before herder ends.
    func start(quits: @escaping @MainActor () -> Void)
    /// Whether herder may show a Live Activity.
    var showsActivities: Bool { get }
    /// Has the audio session record, which records nothing itself.
    func openSession() throws
    func closeSession()
    /// Opens the microphone in that session.
    func record(_ audio: Dictation.Samples.Continuation) throws -> (() -> Void)
    /// Whether the microphone is open, or was, since `openSession`.
    var records: Bool { get }

    /// Starts the Live Activity, in place of any before.
    func show(_ state: AgentActivityState, name: String, link: URL?) throws
    func update(_ state: AgentActivityState)
    /// Ends it with `state`, which stays on the Lock Screen a while.
    func end(_ state: AgentActivityState)

    /// Keeps herder awake in the background for as long as iOS gives it, then calls `over`.
    func stayAwake(_ over: @escaping @MainActor () -> Void)
    /// Lets it sleep, with the client of `fleet`, unless it is on the screen.
    func sleep(_ fleet: Fleet?)
}

#if !os(iOS)
/// The Mac has no such control.
private final class NoPhone: AgentControlPhone {
    struct Missing: Error {}
    var showsActivities: Bool { false }
    var records: Bool { false }
    func start(quits: @escaping @MainActor () -> Void) {}
    func openSession() throws { throw Missing() }
    func closeSession() {}
    func record(_ audio: Dictation.Samples.Continuation) throws -> (() -> Void) { throw Missing() }
    func show(_ state: AgentActivityState, name: String, link: URL?) throws { throw Missing() }
    func update(_ state: AgentActivityState) {}
    func end(_ state: AgentActivityState) {}
    func stayAwake(_ over: @escaping @MainActor () -> Void) {}
    func sleep(_ fleet: Fleet?) {}
}
#endif
