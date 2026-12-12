import Foundation
import Herder

/// The session last open in each project, remembered on this device by the project's id, so
/// switching to the project opens it again.
///
/// The rule: a project remembers a session only while it was open *inside that project*:
/// selected in the project's pane on the Mac and iPad, or pushed from the project's screen on
/// iPhone. A session opened anywhere else (the Board, Chats, a link, a notification) is not
/// remembered for its project until it is viewed inside it. Switching to a project opens the
/// session it remembers while that was viewed there within the last `window`, is still listed
/// and is not archived; otherwise the project opens as it did before, on its list. "Viewed"
/// ends when you leave it: for another session or section, another tab, or another app.
struct ProjectMemory {
    // Only the views use it, on the main actor; `UserDefaults` is not `Sendable`.
    @MainActor static let shared = ProjectMemory()

    /// How recently a session must have been viewed in its project to open again, or to stay
    /// open on coming back to the app: switching projects within minutes keeps your place, but
    /// coming back later, such as after lunch or the next day, starts on the project's list.
    static let window: TimeInterval = 10 * 60

    let defaults: UserDefaults
    let now: () -> Date

    init(defaults: UserDefaults = .standard, now: @escaping () -> Date = Date.init) {
        self.defaults = defaults
        self.now = now
    }

    private static func key(_ projectId: String) -> String { "lastSession." + projectId }

    /// Remembers `session` as the one last viewed in `project`, now, if the project lists it,
    /// archived too: an archived one never opens again, but stays open on coming back.
    func remember(_ session: SessionKey, in project: ProjectGroup) {
        guard let projectId = project.projectId,
              project.sessions.contains(where: { $0.key == session }) else { return }
        defaults.set(["host": session.hostId, "session": session.sessionId, "at": now().timeIntervalSince1970],
                     forKey: Self.key(projectId))
    }

    /// The session to open on switching to `project`: the one last viewed in it, if that was
    /// within the `window` and the project still lists it, not archived.
    func last(in project: ProjectGroup) -> SessionKey? {
        viewed(in: project).flatMap { Self.opens($0, in: project) ? $0 : nil }
    }

    /// Whether `session` is the one last viewed in `project`, less than the `window` ago: if not,
    /// coming back to it shows the project's list instead.
    func viewedRecently(_ session: SessionKey, in project: ProjectGroup) -> Bool {
        viewed(in: project) == session
    }

    /// The session last viewed in `project`, if that was less than the `window` ago.
    private func viewed(in project: ProjectGroup) -> SessionKey? {
        guard let projectId = project.projectId,
              let stored = defaults.dictionary(forKey: Self.key(projectId)),
              let hostId = stored["host"] as? String, let sessionId = stored["session"] as? String,
              let at = stored["at"] as? TimeInterval,
              now().timeIntervalSince1970 - at < Self.window else { return nil }
        return SessionKey(hostId: hostId, sessionId: sessionId)
    }

    private static func opens(_ session: SessionKey, in project: ProjectGroup) -> Bool {
        project.live.contains { $0.key == session && $0.state != .archived }
    }

    /// The session to remember from the Projects tab's stack on iPhone, with the project it
    /// was opened in: the last session pushed over a project's screen.
    static func shown(in path: [NavRoute]) -> (projectId: String, session: SessionKey)? {
        guard case .project(let id) = path.first,
              let session = path.dropFirst().reversed().lazy.compactMap({ route -> SessionKey? in
                  if case .session(let key) = route { return key }
                  return nil
              }).first else { return nil }
        return (id, session)
    }

    /// The Projects tab's stack as it should be after `next`: on entering a project's screen,
    /// its recent session pushed over it in the same change, so the screen never shows first
    /// and Back lands on its list.
    static func reopening(_ next: [NavRoute], from old: [NavRoute], last: (String) -> SessionKey?) -> [NavRoute] {
        guard let id = entered(from: old, to: next), let session = last(id) else { return next }
        return next + [.session(session)]
    }

    /// Whether the Projects tab's stack just opened a project's screen, from the projects'
    /// list or another project, rather than come back to it from a session (where Back must
    /// stay on the list): the project's id, if so.
    static func entered(from old: [NavRoute], to new: [NavRoute]) -> String? {
        guard new.count == 1, case .project(let id) = new[0], old.first != new[0] else { return nil }
        return id
    }
}
