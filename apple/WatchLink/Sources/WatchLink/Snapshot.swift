import Foundation

/// What the watch's widget shows: how many sessions wait for you, and the first two of them.
/// The watch app keeps it in the App Group it shares with the widget; the iPhone app sends it
/// as the sessions waiting for you change.
public struct WatchSnapshot: Codable, Hashable, Sendable {
    public struct Waiting: Codable, Hashable, Sendable {
        public var title: String
        public var updatedAt: Date?

        public init(title: String, updatedAt: Date?) {
            self.title = title
            self.updatedAt = updatedAt
        }
    }

    public var needsYou: Int
    /// The first two sessions waiting for you, newest first.
    public var first: [Waiting]

    public init(needsYou: Int, first: [Waiting]) {
        self.needsYou = needsYou
        self.first = first
    }

    /// The snapshot of the sessions the watch lists.
    public static func of(_ sessions: [WatchSession]) -> WatchSnapshot {
        let waiting = WatchList.ordered(sessions.filter { $0.state == .needsYou }, limit: .max)
        return WatchSnapshot(
            needsYou: waiting.count,
            first: waiting.prefix(2).map { Waiting(title: $0.title, updatedAt: $0.updatedAt) })
    }

    /// Whether the widget shows something else than it did for `shown`: its count or its titles.
    /// Their ages alone move on with the widget's own timeline.
    public func differs(from shown: WatchSnapshot?) -> Bool {
        guard let shown else { return true }
        return needsYou != shown.needsYou || first.map(\.title) != shown.first.map(\.title)
    }

    /// The App Group the watch app and its widget share.
    public static let appGroup = "group.sh.herder.Herder"
    /// Where in the App Group's defaults it is kept, and the key the iPhone sends it under.
    public static let key = "snapshot"

    /// The snapshot kept in `defaults`; `nil` before the watch app has kept one.
    public static func load(from defaults: UserDefaults?) -> WatchSnapshot? {
        guard let data = defaults?.data(forKey: key) else { return nil }
        return try? WatchCoding.decode(WatchSnapshot.self, from: data)
    }

    /// Keeps it in `defaults`, and says whether the widget shows something else now.
    @discardableResult
    public func save(to defaults: UserDefaults?) -> Bool {
        let changed = differs(from: Self.load(from: defaults))
        if let data = try? WatchCoding.encode(self) { defaults?.set(data, forKey: Self.key) }
        return changed
    }
}
