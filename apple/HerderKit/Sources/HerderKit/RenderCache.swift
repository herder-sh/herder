import Foundation

/// What a transcript row renders from its text, kept by what it was rendered from: a row drawn
/// again, as the stack lays it out on scrolling back to it or as the session view updates, takes
/// its text as it was rather than parsing its Markdown and building its text again on the main
/// thread, which made a long transcript hitch as it scrolled. Emptied whole when full: a
/// transcript scrolled end to end renders each text once more.
@MainActor final class RenderCache<Key: Hashable, Value> {
    private var values: [Key: Value] = [:]
    private let limit: Int

    init(limit: Int) { self.limit = limit }

    /// The value kept for `key`, made with `make` the first time.
    func value(_ key: Key, _ make: () -> Value) -> Value {
        if let value = values[key] { return value }
        let value = make()
        if values.count >= limit { values.removeAll(keepingCapacity: true) }
        values[key] = value
        return value
    }
}
