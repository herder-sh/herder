#if os(iOS)
import ActivityKit
import AgentActivity
import AVFoundation
import UIKit
import UserNotifications

/// The iPhone, as `AgentControl` uses it: its audio session, the Live Activity, the setting for
/// notification previews, and the time iOS gives herder in the background.
@MainActor
final class IPhone: AgentControlPhone {
    /// ActivityKit's: herder has an `Activity` of its own.
    private typealias Shown = ActivityKit.Activity<AgentActivityAttributes>

    /// Ends the audio session `openSession` opened, until the recording does.
    private var closing: (() -> Void)?
    private(set) var records = false
    /// The Live Activity on show, by its id.
    private var shown: String?
    /// What is asked of ActivityKit, one after another, so that a late change undoes no later one.
    private var asked: Task<Void, Never>?
    private var awake = UIBackgroundTaskIdentifier.invalid
    private var watching: Task<Void, Never>?

    /// A state that has not changed for longer than this was left behind by a herder that ended:
    /// no recording lasts longer, nor iOS's time after it.
    private nonisolated static let stale: TimeInterval = SpeechEnd.longest + 30
    /// How long the last state stays on the Lock Screen: time to read an answer.
    private static let stays: TimeInterval = 120

    func start(quits: @escaping @MainActor () -> Void) {
        clear()
        NotificationCenter.default.addObserver(forName: UIApplication.willTerminateNotification, object: nil, queue: .main) { _ in
            // Posted on the main thread.
            MainActor.assumeIsolated { quits() }
        }
    }

    // MARK: The microphone

    func openSession() throws {
        closeSession()
        records = false
        do {
            closing = try Dictation.openSession()
        } catch {
            // To an app in the background iOS may refuse a session that silences others' sound.
            closing = try Dictation.openSession(mixing: true)
        }
        // The microphone keeps herder awake from here.
        rest()
    }

    func closeSession() {
        closing?()
        closing = nil
    }

    func record(_ audio: Dictation.Samples.Continuation) throws -> (() -> Void) {
        let close = closing ?? {}
        closing = nil
        let stop = try Dictation.record(audio, closing: close)
        records = true
        return stop
    }

    // MARK: The Live Activity

    var showsActivities: Bool { ActivityAuthorizationInfo().areActivitiesEnabled }

    func show(_ state: AgentActivityState, name: String, link: URL?) throws {
        clear()
        shown = try Shown.request(attributes: AgentActivityAttributes(name: name, link: link), content: Self.content(state)).id
    }

    func update(_ state: AgentActivityState) {
        guard let shown else { return }
        ask { await Self.each(shown) { await $0.update(Self.content(state)) } }
    }

    func end(_ state: AgentActivityState) {
        guard let shown else { return }
        self.shown = nil
        let gone = Date.now.addingTimeInterval(Self.stays)
        ask { await Self.each(shown) { await $0.end(Self.content(state), dismissalPolicy: .after(gone)) } }
    }

    /// Takes every one off the Lock Screen that is there now, but none that begins after.
    private func clear() {
        shown = nil
        let old = Shown.activities.map(\.id)
        ask { for id in old { await Self.each(id) { await $0.end(nil, dismissalPolicy: .immediate) } } }
    }

    private func ask(_ change: @escaping @Sendable () async -> Void) {
        let before = asked
        asked = Task {
            await before?.value
            await change()
        }
    }

    private nonisolated static func content(_ state: AgentActivityState) -> ActivityContent<AgentActivityState> {
        ActivityContent(state: state, staleDate: state.kind.goesOn ? .now.addingTimeInterval(stale) : nil)
    }

    /// Found by its id, off the main actor: an activity cannot be sent there from it.
    private nonisolated static func each(_ id: String, _ change: @Sendable (ActivityKit.Activity<AgentActivityAttributes>) async -> Void) async {
        for activity in ActivityKit.Activity<AgentActivityAttributes>.activities where activity.id == id { await change(activity) }
    }

    // MARK: Notifications

    func showsPreviews() async -> Bool {
        let settings = await UNUserNotificationCenter.current().notificationSettings()
        // `whenAuthenticated`, which is iOS's own default, hides them on a locked iPhone. Nor does
        // one that shows no notification of herder's there show what one would say.
        return settings.authorizationStatus == .authorized && settings.lockScreenSetting == .enabled
            && settings.showPreviewsSetting == .always
    }

    func notify(_ answer: String, from name: String, of agent: SessionKey) async {
        await RequestNotifier.shared.answered(answer, from: name, of: agent)
    }

    // MARK: The background

    func stayAwake(_ over: @escaping @MainActor () -> Void) {
        rest()
        awake = UIApplication.shared.beginBackgroundTask(withName: "agent-control") { [weak self] in
            // iOS calls it on the main thread, and ends the app unless the task ends now.
            MainActor.assumeIsolated {
                over()
                self?.rest()
            }
        }
        // Before that, while there is time left to say so on the Lock Screen.
        watching = Task { [clock = ContinuousClock()] in
            let latest = clock.now + .seconds(120)
            while (try? await Task.sleep(for: .milliseconds(500))) != nil {
                if clock.now > latest || UIApplication.shared.backgroundTimeRemaining < 5 { return over() }
            }
        }
    }

    func sleep(_ fleet: Fleet?) {
        // What it was asked to show last goes out first.
        let last = asked
        Task {
            await last?.value
            // Listening anew by then.
            guard closing == nil, !Dictation.isActive else { return }
            if UIApplication.shared.applicationState != .active { fleet?.suspend() }
            rest()
        }
    }

    private func rest() {
        watching?.cancel()
        watching = nil
        guard awake != .invalid else { return }
        UIApplication.shared.endBackgroundTask(awake)
        awake = .invalid
    }
}
#endif
