import Foundation

/// What the Live Activity shows: words only, which the app has already chosen, as anybody who
/// holds the locked iPhone can read them.
public struct AgentActivityState: Codable, Hashable, Sendable {
    public enum Kind: String, Codable, Sendable {
        /// herder records.
        case listening
        /// The recording has ended; something is still on its way.
        case working
        case answer
        /// Nothing more comes.
        case ended
        case failed

        /// Whether herder still has something to do, so that a state that stays is out of date.
        public var goesOn: Bool { self == .listening || self == .working }
    }

    /// What its button does. On a locked iPhone iOS asks for Face ID or the passcode first.
    public enum Action: String, Codable, Sendable { case send, undo }

    public var kind: Kind
    public var title: String
    /// What was said so far, or the agent's answer.
    public var text: String?
    public var hint: String?
    public var action: Action?

    /// The most of `text` that is kept: Apple allows a Live Activity 4 KB in all.
    static let longest = 400

    public init(_ kind: Kind, _ title: String, text: String? = nil, hint: String? = nil, action: Action? = nil) {
        self.kind = kind
        self.title = title
        // The latest words said, but the start of an answer.
        self.text = text.flatMap { text in
            guard !text.isEmpty else { return nil }
            guard text.count > Self.longest else { return text }
            return kind == .answer ? text.prefix(Self.longest) + "…" : "…" + text.suffix(Self.longest)
        }
        self.hint = hint
        self.action = action
    }

    /// What shows once `stale`: herder was closed while it still had something to do.
    public func shown(stale: Bool) -> AgentActivityState {
        guard stale, kind.goesOn else { return self }
        return AgentActivityState(.failed, "herder stopped", hint: "Open herder to see what your agent got.")
    }
}

#if os(iOS)
import ActivityKit

/// The Live Activity, by which the app starts it and the extension draws it.
public struct AgentActivityAttributes: ActivityAttributes {
    public typealias ContentState = AgentActivityState

    /// The agent's name.
    public let name: String
    /// Opens the agent's chat, after Face ID or the passcode on a locked iPhone.
    public let link: URL?

    public init(name: String, link: URL?) {
        self.name = name
        self.link = link
    }
}
#endif
