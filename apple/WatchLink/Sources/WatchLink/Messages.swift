import Foundation

/// A session as the watch lists it.
public struct WatchSession: Codable, Hashable, Sendable, Identifiable {
    /// Where a session stands, as far as the watch tells: waiting for you, working, or neither.
    public enum State: String, Codable, Hashable, Sendable {
        case needsYou, running, idle
    }

    /// The session's machine and id, "host/session"; see `WatchSession.id(host:session:)`.
    public var id: String
    public var title: String
    public var state: State
    /// The question it asks you, or the last thing it said, as prose.
    public var line: String
    /// When it last did something.
    public var updatedAt: Date?

    public init(id: String, title: String, state: State, line: String, updatedAt: Date?) {
        self.id = id
        self.title = title
        self.state = state
        self.line = line
        self.updatedAt = updatedAt
    }

    /// The id of `session` on `host`.
    public static func id(host: String, session: String) -> String { "\(host)/\(session)" }

    /// The machine and the session an id names; `nil` for one that names neither.
    public static func parts(of id: String) -> (host: String, session: String)? {
        guard let slash = id.firstIndex(of: "/") else { return nil }
        let host = String(id[..<slash]), session = String(id[id.index(after: slash)...])
        return host.isEmpty || session.isEmpty ? nil : (host, session)
    }
}

/// A session's latest reply, as the watch reads it.
public struct WatchReply: Codable, Hashable, Sendable {
    public var id: String
    public var title: String
    public var state: WatchSession.State
    /// The agent's latest reply as prose (`WatchProse.plain`); empty before it has said anything.
    public var text: String

    public init(id: String, title: String, state: WatchSession.State, text: String) {
        self.id = id
        self.title = title
        self.state = state
        self.text = text
    }
}

/// What the watch asks the iPhone.
public enum WatchRequest: Codable, Hashable, Sendable {
    /// The sessions to list. The watch shows its list from now on.
    case sessions
    /// A session's latest reply. The watch shows that session from now on.
    case reply(id: String)
    /// Sends `text` to a session, as the iPhone's composer would: queued behind a running turn.
    case send(id: String, text: String)
    /// A piece of a reply spoken on the watch, which cannot turn speech into text: the iPhone
    /// gathers the pieces of recording `id` and, at the `last`, answers with its words.
    case speech(id: String, audio: Data, last: Bool)
    /// The watch app closed: the iPhone pushes nothing more.
    case closed
}

/// What the iPhone answers, or pushes while the watch app is open.
public enum WatchMessage: Codable, Hashable, Sendable {
    case sessions([WatchSession])
    case reply(WatchReply)
    /// The words of a spoken reply, empty when none were heard.
    case transcript(String)
    /// Done, with nothing to show.
    case ok
    /// The session's machine refused it, in words.
    case failed(String)
    /// The iPhone app reached no machine in time.
    case unavailable
}

/// The messages in the form WatchConnectivity carries them.
public enum WatchCoding {
    public static func encode(_ value: some Encodable) throws -> Data {
        try JSONEncoder().encode(value)
    }

    public static func decode<T: Decodable>(_ type: T.Type, from data: Data) throws -> T {
        try JSONDecoder().decode(type, from: data)
    }
}
