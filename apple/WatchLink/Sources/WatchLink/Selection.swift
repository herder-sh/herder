import Foundation

/// Which sessions the watch lists, and in what order.
public enum WatchList {
    /// The most the watch lists: a wrist scrolls a short list only.
    public static let limit = 15

    /// The sessions waiting for you first, then the ones working, then the rest; each group the
    /// most recent first. At most `limit`, so the oldest idle sessions go first.
    public static func ordered(_ sessions: [WatchSession], limit: Int = limit) -> [WatchSession] {
        let sorted = sessions.sorted { a, b in
            if a.state != b.state { return rank(a.state) < rank(b.state) }
            let at = a.updatedAt ?? .distantPast, bt = b.updatedAt ?? .distantPast
            if at != bt { return at > bt }
            return a.id < b.id
        }
        return Array(sorted.prefix(limit))
    }

    /// How many of `sessions` wait for you.
    public static func needsYou(_ sessions: [WatchSession]) -> Int {
        sessions.filter { $0.state == .needsYou }.count
    }

    private static func rank(_ state: WatchSession.State) -> Int {
        switch state {
        case .needsYou: 0
        case .running: 1
        case .idle: 2
        }
    }
}

/// How long ago something happened, as short as a watch row has room for: "now", "3m", "2h",
/// "4d", "6w".
public enum WatchAge {
    public static func text(since date: Date?, now: Date = .now) -> String {
        guard let date else { return "" }
        let minutes = Int(max(0, now.timeIntervalSince(date)) / 60)
        switch minutes {
        case ..<1: return "now"
        case ..<60: return "\(minutes)m"
        case ..<(24 * 60): return "\(minutes / 60)h"
        case ..<(7 * 24 * 60): return "\(minutes / (24 * 60))d"
        default: return "\(minutes / (7 * 24 * 60))w"
        }
    }
}
