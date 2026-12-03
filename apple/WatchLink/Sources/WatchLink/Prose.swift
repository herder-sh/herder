import Foundation

/// An agent's Markdown as prose a wrist can read: its marks dropped, code blocks, diffs and
/// tables left to the phone, inline code kept as plain text.
public enum WatchProse {
    /// The most of a reply the watch shows; the rest is the phone's.
    public static let limit = 1500

    /// `markdown` as paragraphs of plain text, separated by blank lines, at most `limit`
    /// characters. A list item keeps a line of its own, a bullet "•" or its number before it.
    public static func plain(_ markdown: String, limit: Int = limit) -> String {
        var paragraphs: [String] = []
        var lines: [String] = []
        var lastWasItem = false
        var fence: String?
        func endParagraph() {
            if !lines.isEmpty { paragraphs.append(lines.joined(separator: "\n")) }
            lines = []
            lastWasItem = false
        }
        for raw in markdown.split(omittingEmptySubsequences: false, whereSeparator: \.isNewline) {
            let line = raw.trimmingCharacters(in: .whitespaces)
            if let open = fence {
                if line.hasPrefix(open) { fence = nil }
                continue
            }
            if line.hasPrefix("```") || line.hasPrefix("~~~") {
                endParagraph()
                fence = String(line.prefix(3))
                continue
            }
            // Tables and rules are the phone's too.
            if line.isEmpty || line.hasPrefix("|") || isRule(line) {
                endParagraph()
                continue
            }
            var text = Substring(line)
            if let match = text.wholeMatch(of: #/#{1,6}\s+(.*?)[\s#]*/#) {
                endParagraph()
                lines = [inline(String(match.1))]
                endParagraph()
                continue
            }
            while text.hasPrefix(">") { text = text.dropFirst().drop { $0 == " " } }
            if let item = listItem(text) {
                lines.append(item)
                lastWasItem = true
            } else if text.isEmpty {
                continue
            } else if let last = lines.last, !(lastWasItem && raw.first?.isWhitespace == false) {
                // A soft line break: the paragraph, or the list item it is indented under, goes on.
                lines[lines.count - 1] = last + " " + inline(String(text))
            } else {
                lines.append(inline(String(text)))
                lastWasItem = false
            }
        }
        endParagraph()
        return capped(paragraphs.joined(separator: "\n\n"), limit: limit)
    }

    /// The end of a reply, to show above what you sent to it: its last sentences that fit in
    /// `limit` characters, else its last words, after an ellipsis. All of it when it fits.
    public static func tail(_ text: String, limit: Int = 70) -> String {
        let flat = text.split(whereSeparator: \.isWhitespace).joined(separator: " ")
        guard flat.count > limit else { return flat }
        let minimum = flat.index(flat.endIndex, offsetBy: -limit)
        var index = flat.startIndex
        while index < flat.endIndex {
            let next = flat.index(after: index)
            if next < flat.endIndex, ".?!".contains(flat[index]), flat[next] == " " {
                let start = flat.index(after: next)
                if start >= minimum { return "…" + String(flat[start...]) }
            }
            index = next
        }
        let words = flat[minimum...]
        let start = words.firstIndex(of: " ").map { words.index(after: $0) } ?? words.startIndex
        return "…" + String(words[start...])
    }

    /// `text` cut at the last word that fits in `limit` characters, with an ellipsis.
    static func capped(_ text: String, limit: Int) -> String {
        guard text.count > limit else { return text }
        var cut = text.prefix(limit)
        if let space = cut.lastIndex(where: \.isWhitespace) { cut = cut[..<space] }
        while let last = cut.last, last.isWhitespace || ",;:".contains(last) { cut = cut.dropLast() }
        return String(cut) + "…"
    }

    /// A line of only "---", "***" or "___", spaced or not: a thematic break.
    private static func isRule(_ line: String) -> Bool {
        let marks = line.filter { !$0.isWhitespace }
        guard marks.count >= 3, let first = marks.first, "-*_".contains(first) else { return false }
        return marks.allSatisfy { $0 == first }
    }

    /// A list item's text with "•" or its number before it; `nil` for a line that is none.
    private static func listItem(_ line: Substring) -> String? {
        if let match = line.wholeMatch(of: #/[-*+]\s+(?:\[[ xX]\]\s+)?(.*)/#) {
            return "• " + inline(String(match.1))
        }
        if let match = line.wholeMatch(of: #/(\d{1,3}[.)])\s+(.*)/#) {
            return "\(match.1) " + inline(String(match.2))
        }
        return nil
    }

    /// A line's inline marks dropped: emphasis, links, images, autolinks and the backticks
    /// around inline code, whose text stays as written.
    static func inline(_ line: String) -> String {
        // Odd pieces are inline code, between backticks; an unmatched backtick is text.
        var pieces = line.split(separator: "`", omittingEmptySubsequences: false).map(String.init)
        if pieces.count.isMultiple(of: 2) {
            let last = pieces.removeLast()
            pieces[pieces.count - 1] += "`" + last
        }
        return pieces.enumerated().map { index, piece in
            index.isMultiple(of: 2) ? marksDropped(piece) : piece
        }.joined()
    }

    private static func marksDropped(_ text: String) -> String {
        text
            .replacing(#/!\[([^\]]*)\]\([^)]*\)/#) { String($0.1) }
            .replacing(#/\[([^\]]+)\]\([^)]*\)/#) { String($0.1) }
            .replacing(#/<(https?://[^>\s]+)>/#) { String($0.1) }
            .replacing(#/\*\*(.+?)\*\*/#) { String($0.1) }
            .replacing(#/__(.+?)__/#) { String($0.1) }
            .replacing(#/~~(.+?)~~/#) { String($0.1) }
            .replacing(#/(^|[^\w*])\*([^\s*](?:[^*]*[^\s*])?)\*(?=$|[^\w*])/#) { "\($0.1)\($0.2)" }
            .replacing(#/(^|[^\w_])_([^\s_](?:[^_]*[^\s_])?)_(?=$|[^\w_])/#) { "\($0.1)\($0.2)" }
    }
}
