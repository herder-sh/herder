import Foundation

/// The composer's text: what the user typed, with a marker for each image and each long paste,
/// `[Image #N]` and `[Pasted text #N]`, numbered in the order they were added. The composer
/// draws the markers as chips; an image's marker goes to the agent as is, so the prompt can
/// refer to it, and a paste's is replaced by the text when the prompt is sent. A skill the
/// session has, mentioned as `$name`, is a marker too, sent as is.
enum PromptText {
    enum Kind: Hashable {
        case image, paste, skill

        fileprivate var word: String { self == .image ? "Image" : "Pasted text" }
    }

    /// A marker in the text: the `number`th image or paste, or the skill `name`.
    struct Token: Hashable {
        let kind: Kind
        let number: Int
        /// The skill's name; empty for an image or a paste.
        var name = ""
        var marker: String { kind == .skill ? "$\(name)" : PromptText.marker(kind, number) }
    }

    static func marker(_ kind: Kind, _ number: Int) -> String { "[\(kind.word) #\(number)]" }

    /// `words` with a marker at the end for each of `count` images, which follow `before` others.
    static func marking(_ words: String, images count: Int, after before: Int = 0) -> String {
        ([words].filter { !$0.isEmpty } + (0..<count).map { marker(.image, before + $0 + 1) }).joined(separator: " ")
    }

    /// The text's markers, in order, with where they are: each image and paste, and each
    /// mention of one of `skills`, a `$name` that starts a word and ends one.
    static func tokens(in text: String, skills: Set<String> = []) -> [(range: Range<String.Index>, token: Token)] {
        var found: [(range: Range<String.Index>, token: Token)] = text.matches(of: /\[(Image|Pasted text) #(\d+)\]/)
            .compactMap { match in
                guard let number = Int(match.output.2) else { return nil }
                return (match.range, Token(kind: match.output.1 == "Image" ? .image : .paste, number: number))
            }
        guard !skills.isEmpty else { return found }
        for match in text.matches(of: /(^|\s)\$([a-z0-9-]+)(?![a-z0-9-])/) where skills.contains(String(match.output.2)) {
            let name = match.output.2
            found.append((text.index(before: name.startIndex)..<name.endIndex,
                          Token(kind: .skill, number: 0, name: String(name))))
        }
        return found.sorted { $0.range.lowerBound < $1.range.lowerBound }
    }

    /// Whether pasted text is long enough to go in as a chip rather than inline.
    static func isLong(_ pasted: String) -> Bool {
        pasted.count >= 1000 || pasted.reduce(0) { $1 == "\n" ? $0 + 1 : $0 } >= 15
    }

    /// The prompt as sent: each paste's marker replaced by its text.
    static func expand(_ text: String, pastes: [String]) -> String {
        var out = text
        for (index, paste) in pastes.enumerated().reversed() {
            out = out.replacingOccurrences(of: marker(.paste, index + 1), with: paste)
        }
        return out
    }

    /// Drops the items of a kind whose marker is gone from the text, and renumbers the markers
    /// after each, so markers and items stay one to one.
    static func prune<Item>(_ kind: Kind, items: inout [Item], text: inout String) {
        for index in items.indices.reversed() where !text.contains(marker(kind, index + 1)) {
            remove(kind, at: index, items: &items, text: &text)
        }
    }

    /// Removes an item with its marker, renumbering the markers after it.
    static func remove<Item>(_ kind: Kind, at index: Int, items: inout [Item], text: inout String) {
        let count = items.count
        items.remove(at: index)
        text = text.replacingOccurrences(of: marker(kind, index + 1) + " ", with: "")
            .replacingOccurrences(of: marker(kind, index + 1), with: "")
        for number in (index + 2)..<(count + 1) {
            text = text.replacingOccurrences(of: marker(kind, number), with: marker(kind, number - 1))
        }
    }
}

/// Pending comments are plain prompt text by the time they reach the session or its queue.
extension PromptText {
    static func commenting(_ text: String, comments: [PassageComment]) -> String {
        let blocks = comments.compactMap { item -> String? in
            let raw = item.quote.replacingOccurrences(of: "\r\n", with: "\n")
                .replacingOccurrences(of: "\r", with: "\n")
            guard !raw.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return nil }
            var lines = raw.components(separatedBy: "\n").map { line in
                String(line.reversed().drop(while: { $0 == " " || $0 == "\t" }).reversed())
            }
            while lines.first?.isEmpty == true { lines.removeFirst() }
            while lines.last?.isEmpty == true { lines.removeLast() }
            if item.isCode {
                // A fence longer than any run in the code cannot close inside the quote.
                let run = raw.reduce(into: (current: 0, max: 0)) { result, char in
                    result.current = char == "`" ? result.current + 1 : 0
                    result.max = Swift.max(result.max, result.current)
                }.max
                let fence = String(repeating: "`", count: max(3, run + 1))
                lines = [fence] + lines + [fence]
            } else {
                lines = lines.map { line in
                    let trimmed = line.drop(while: { $0 == " " || $0 == "\t" })
                    return trimmed.hasPrefix(">") ? String(line.prefix(line.count - trimmed.count)) + "\\" + trimmed : line
                }
            }
            let quote = lines.map { $0.isEmpty ? ">" : "> " + $0 }.joined(separator: "\n")
            let comment = item.comment.trimmingCharacters(in: .whitespacesAndNewlines)
                .components(separatedBy: "\n").map { line in
                    let trimmed = line.drop(while: { $0 == " " || $0 == "\t" })
                    return trimmed.hasPrefix(">") ? String(line.prefix(line.count - trimmed.count)) + "\\" + trimmed : line
                }.joined(separator: "\n")
            return quote + (comment.isEmpty ? "" : "\n\n" + comment)
        }
        return (blocks + (text.isEmpty ? [] : [text])).joined(separator: "\n\n")
    }
}
