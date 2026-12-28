import Foundation
import Herder
import Observation

/// What was typed and not sent yet, kept on this device per project for a new session and
/// per session for an open one, so going elsewhere or quitting the app loses none of it.
@MainActor @Observable
final class PromptDrafts {
    struct Content: Codable, Equatable {
        struct Picture: Codable, Equatable {
            let mediaType: String
            let data: Data
        }

        struct Document: Codable, Equatable {
            let name: String
            let data: Data
        }

        /// A request for a session on the best machine that a draft was sent with.
        struct Request: Codable, Equatable {
            /// Its own id on this device: a draft can be sent again while one before it waits.
            var id = UUID().uuidString
            /// The key of the draft it was sent from.
            let draftKey: String
            let hub: HostId
            /// The hub's id for it, once the hub took it.
            var placement: PlacementId?
        }

        var text = ""
        var images: [Picture] = []
        var files: [Document] = []
        var comments: [PassageComment]?
        /// The new session it starts, for a draft that is not a session's.
        var draft: Draft?
        /// What it was sent with, for a draft held until its session is placed (`hold`).
        var request: Request?

        init(text: String, images: [Herder.Image], files: [PromptFile] = [], comments: [PassageComment] = [], draft: Draft? = nil) {
            self.text = text
            self.images = images.map { Picture(mediaType: $0.mediaType, data: $0.data) }
            self.files = files.map { Document(name: $0.name, data: $0.data) }
            self.comments = comments
            self.draft = draft
        }

        var herderImages: [Herder.Image] { images.map { Herder.Image(mediaType: $0.mediaType, data: $0.data) } }
        var promptFiles: [PromptFile] { files.map { PromptFile(name: $0.name, data: $0.data) } }
        var isEmpty: Bool {
            text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && images.isEmpty && files.isEmpty && (comments?.isEmpty ?? true)
        }
    }

    @ObservationIgnored private var passages: [String: PassageComments] = [:]

    func passageComments(for key: String) -> PassageComments {
        if let kept = passages[key] { return kept }
        let kept = PassageComments()
        kept.items = load(key)?.comments ?? []
        passages[key] = kept
        return kept
    }

    /// The folder the drafts are files in, one per project or session, and one per request held.
    @ObservationIgnored let directory: URL
    /// The new sessions written and not started, the last written first.
    private(set) var unsent: [Content] = []
    /// The requests whose drafts are held until their sessions are placed, by their own id.
    private(set) var requests: [String: Content.Request] = [:]
    /// How often what was held came back to the draft kept by each key: one that is open takes
    /// it in as this changes.
    private(set) var returned: [String: Int] = [:]
    /// Drafts dropped while open, so leaving them does not keep them again; opening one anew
    /// takes it back.
    @ObservationIgnored private var dropped: Set<String> = []
    /// What could not be written, as on a full disk: kept until the app quits.
    @ObservationIgnored private var unwritten: [URL: Content] = [:]

    init(directory: URL) {
        self.directory = directory
        let written = URLResourceKey.contentModificationDateKey
        let files = (try? FileManager.default.contentsOfDirectory(at: directory, includingPropertiesForKeys: [written])) ?? []
        let contents = files.compactMap { file in Self.read(file).map { (file: file, content: $0) } }
        for (_, content) in contents {
            if let request = content.request { requests[request.id] = request }
        }
        unsent = contents
            .compactMap { file, content -> (content: Content, date: Date)? in
                guard content.draft != nil, content.request == nil else { return nil }
                return (content, (try? file.resourceValues(forKeys: [written]))?.contentModificationDate ?? .distantPast)
            }
            .sorted { $0.date > $1.date }
            .map(\.content)
    }

    static let shared = PromptDrafts(directory: FileManager.default
        .urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        .appendingPathComponent("herder/drafts", isDirectory: true))

    /// What a session's draft is kept by; apart from any project's or repository's.
    static func key(_ session: SessionKey) -> String { "session:\(session.hostId)/\(session.sessionId)" }

    /// What the person's agent's draft is kept by, whichever session it runs in, and while none
    /// runs: what was written to it is there once it does.
    static let agentKey = "agent"

    /// What `session`'s draft is kept by in `fleet`.
    static func key(_ session: SessionKey, in fleet: Fleet) -> String {
        fleet.isPersonalAgent(session) ? agentKey : key(session)
    }

    /// The draft kept by `key`: a new session's project or repository, or a session's.
    func load(_ key: String) -> Content? {
        dropped.remove(key)
        return read(file(key))
    }

    /// Keeps the draft, or forgets it once it is empty.
    func save(_ content: Content, for key: String) {
        guard !dropped.contains(key) else { return }
        unsent.removeAll { $0.draft?.key == key }
        if !content.isEmpty, content.draft != nil { unsent.insert(content, at: 0) }
        guard !content.isEmpty else {
            remove(file(key))
            return
        }
        write(content, to: file(key))
    }

    /// What an open composer shows once its draft, `typed` so far, is kept by `now` rather than
    /// `old`: the draft kept there. A session that turns out to be the person's agent's takes
    /// what was typed along, after what its draft held.
    /// Its passage comments go the same way, in the objects the views show.
    func carry(_ typed: Content, from old: String, to now: String) -> Content {
        let before = passageComments(for: old), after = passageComments(for: now)
        var typed = typed
        typed.comments = before.items
        guard now == Self.agentKey, !typed.isEmpty else {
            save(typed, for: old)
            return load(now) ?? Content(text: "", images: [])
        }
        after.items += before.items
        before.items = []
        var both = typed
        if let kept = load(now) {
            both.text = [kept.text, typed.text].filter { !$0.isEmpty }.joined(separator: "\n\n")
            both.images = kept.images + typed.images
            both.files = kept.files + typed.files
        }
        both.comments = after.items
        save(both, for: now)
        save(Content(text: "", images: []), for: old)
        return both
    }

    /// The composers open on a draft, each taking words for its end and what they replace there
    /// (`putting`): what they show is newer than what is kept.
    @ObservationIgnored private var open: [(id: UUID, key: String, add: (String, String) -> Void)] = []

    /// A composer of the draft kept by `key` came on show (`add` given) or went (`nil`).
    func composer(_ id: UUID, of key: String, add: ((String, String) -> Void)?) {
        open.removeAll { $0.id == id }
        if let add { open.append((id, key, add)) }
    }

    /// Puts `words` at the end of the draft kept by `key`; `instead` of what was put there before
    /// them, unless the person changed that.
    func append(_ words: String, to key: String, instead: String = "") {
        if let composer = open.last(where: { $0.key == key }) { composer.add(words, instead) }
        // Kept in any case: herder may quit before the composer keeps what it shows.
        var content = load(key) ?? Content(text: "", images: [])
        content.text = Self.putting(words, to: content.text, instead: instead)
        save(content, for: key)
    }

    /// Takes `words` off the end of the draft kept by `key`, unless the person changed them.
    func remove(_ words: String, from key: String) {
        if !words.isEmpty { append("", to: key, instead: words) }
    }

    /// `draft` with `words` at its end, in place of `instead` when it ends with that.
    static func putting(_ words: String, to draft: String, instead: String) -> String {
        let ends = draft.hasSuffix(instead)
        var before = ends ? String(draft.dropLast(instead.count)) : draft
        if !words.isEmpty { return Dictation.appending(words, to: before) }
        // The space that came with what is gone.
        while ends, before.last?.isWhitespace == true { before.removeLast() }
        return before
    }

    /// Keeps `content`, sent from `draft` to the hub `hub` for a session on the best machine,
    /// apart from the draft, until the session is placed (`placed`) or it is put back
    /// (`putBack`): the app can quit meanwhile, and the hub forgets a request as it restarts.
    /// Returns the id it is held by.
    func hold(_ content: Content, from draft: Draft, for hub: HostId) -> String {
        let request = Content.Request(draftKey: draft.key, hub: hub)
        var held = content
        held.draft = draft
        held.request = request
        requests[request.id] = request
        write(held, to: heldFile(request.id))
        return request.id
    }

    /// What is held for the request `id`.
    func held(_ id: String) -> Content? {
        requests[id] == nil ? nil : read(heldFile(id))
    }

    /// The request held here that its hub took as `placement`.
    func request(of placement: PlacementId) -> Content.Request? {
        requests.values.first { $0.placement == placement }
    }

    /// Whether the draft kept by `key` was sent in a request still held.
    func holdsAny(from key: String) -> Bool { requests.values.contains { $0.draftKey == key } }

    /// The hub took the request `id`, as `placement`.
    func took(_ placement: PlacementId, for id: String) {
        guard var request = requests[id] else { return }
        request.placement = placement
        requests[id] = request
        guard var content = read(heldFile(id)) else { return }
        content.request = request
        write(content, to: heldFile(id))
    }

    /// The session of the request `id` is placed, with all that was held.
    func placed(_ id: String) {
        requests[id] = nil
        remove(heldFile(id))
    }

    /// Puts what is held for the request `id` back in its draft, before whatever was written
    /// there since. Nothing held changes nothing.
    func putBack(_ id: String) {
        guard let request = requests[id] else { return }
        if var content = held(id) {
            content.request = nil
            restore(content, for: request.draftKey)
        }
        if unwritten[file(request.draftKey)] == nil {
            placed(id)
        } else {
            // The draft is in memory alone: what was held stays on disk, for the next launch.
            requests[id] = nil
        }
        returned[request.draftKey, default: 0] += 1
    }

    /// Moves `content` from the draft `from` to the draft `to`, as the prompt goes along when a
    /// draft moves to another project: `to` keeps its own draft when there is nothing to take.
    func move(_ content: Content, from: String, to: String) {
        guard from != to else { return }
        if !content.isEmpty { save(content, for: to) }
        save(Content(text: "", images: []), for: from)
    }

    /// Puts back a prompt that could not be sent, before whatever was written there since, so
    /// neither is lost.
    func restore(_ content: Content, for key: String) {
        dropped.remove(key)
        var restored = content
        if let since = read(file(key)), !since.isEmpty {
            restored.text = [content.text, since.text].filter { !$0.isEmpty }.joined(separator: "\n\n")
            restored.images += since.images
            restored.files += since.files
            restored.comments = (restored.comments ?? []) + (since.comments ?? [])
        }
        save(restored, for: key)
    }

    /// Forgets a new session's draft, open or not.
    func drop(_ draft: Draft) {
        save(Content(text: "", images: []), for: draft.key)
        dropped.insert(draft.key)
    }

    private static func read(_ file: URL) -> Content? {
        (try? Data(contentsOf: file)).flatMap { try? JSONDecoder().decode(Content.self, from: $0) }
    }

    private func write(_ content: Content, to file: URL) {
        try? FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        do {
            try JSONEncoder().encode(content).write(to: file, options: .atomic)
            unwritten[file] = nil
        } catch {
            unwritten[file] = content
        }
    }

    private func read(_ file: URL) -> Content? { unwritten[file] ?? Self.read(file) }

    private func remove(_ file: URL) {
        unwritten[file] = nil
        try? FileManager.default.removeItem(at: file)
    }

    private func heldFile(_ id: String) -> URL { file("held:" + id) }

    private func file(_ key: String) -> URL {
        let name = key.addingPercentEncoding(withAllowedCharacters: .alphanumerics) ?? key
        return directory.appendingPathComponent(name + ".json")
    }
}
