import Foundation

/// What the watch app last showed: its sessions and the replies it read of them. The app keeps
/// it, and opens on it at once while it asks the iPhone for what is new.
public struct WatchShown: Codable, Hashable, Sendable {
    public var sessions: [WatchSession]
    public var replies: [String: WatchReply]

    /// `replies` of `sessions` only: one no longer listed is not shown again.
    public init(sessions: [WatchSession], replies: [String: WatchReply]) {
        self.sessions = sessions
        let listed = Set(sessions.map(\.id))
        self.replies = replies.filter { listed.contains($0.key) }
    }

    /// Where in the watch app's defaults it is kept.
    public static let key = "shown"

    /// What `defaults` keeps; `nil` before the watch has shown anything.
    public static func load(from defaults: UserDefaults?) -> WatchShown? {
        guard let data = defaults?.data(forKey: key) else { return nil }
        return try? WatchCoding.decode(WatchShown.self, from: data)
    }

    public func save(to defaults: UserDefaults?) {
        if let data = try? WatchCoding.encode(self) { defaults?.set(data, forKey: Self.key) }
    }
}
