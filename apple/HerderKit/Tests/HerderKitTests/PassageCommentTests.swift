import Foundation
import Observation
import Synchronization
import Testing
@testable import HerderKit

struct PassageCommentTests {
    @Test func escapesCommentMarkersAndPreservesNonbreakingSpace() {
        #expect(PromptText.commenting("", comments: [item("one\u{00a0} \t\ntwo\t", "> Why?\n  > Again")])
                == "> one\u{00a0}\n> two\n\n\\> Why?\n  \\> Again")
    }

    private func item(_ quote: String, _ comment: String = "") -> PassageComment {
        PassageComment(message: "turn/reply", segment: "0/text", range: NSRange(location: 0, length: quote.utf16.count),
                       quote: quote, comment: comment)
    }

    @MainActor @Test func addingAndRemovingAHighlightInvalidatesOnlyItsPassage() {
        let comments = PassageComments()
        let changed = Mutex<[Int]>([])
        let note = PassageComment(message: "reply-17", segment: "0/text", range: NSRange(location: 0, length: 4),
                                  quote: "text", comment: "Why?")
        func observeRows() {
            for index in 0..<100 {
                withObservationTracking {
                    _ = comments["reply-\(index)", "0/text"]
                } onChange: {
                    changed.withLock { $0.append(index) }
                }
            }
            withObservationTracking {
                _ = comments["reply-17", "1/code"]
            } onChange: {
                Issue.record("A sibling code block was invalidated")
            }
        }
        observeRows()
        comments.items.append(note)
        #expect(changed.withLock { $0 } == [17])
        #expect(comments["reply-17", "0/text"] == [note])
        // Untouched observers from the first pass still watch their own rows.
        changed.withLock { $0.removeAll() }
        withObservationTracking {
            _ = comments["reply-17", "0/text"]
        } onChange: {
            changed.withLock { $0.append(17) }
        }
        comments.remove(note.id)
        #expect(changed.withLock { $0 } == [17])
        #expect(comments["reply-17", "0/text"].isEmpty)
    }

    @Test func multilineQuotesIncludeBlankLines() {
        #expect(PromptText.commenting("", comments: [item("  first\n\nsecond  ", "Explain")])
                == ">   first\n>\n> second\n\nExplain")
    }

    @Test func markdownCharactersAndMarkersStayLiteral() {
        #expect(PromptText.commenting("Next", comments: [item("**bold** `code` > quote [Pasted text #1]", "# Why?")])
                == "> **bold** `code` > quote [Pasted text #1]\n\n# Why?\n\nNext")
    }

    @Test func emptyCommentIsQuoteOnly() {
        #expect(PromptText.commenting("", comments: [item("passage", " \n ")]) == "> passage")
    }

    @Test func severalCommentsPrecedeOwnText() {
        #expect(PromptText.commenting("My prompt", comments: [item("one", "First"), item("two", "Second")])
                == "> one\n\nFirst\n\n> two\n\nSecond\n\nMy prompt")
    }

    @MainActor @Test func removingOnePreservesOrderAndFullQuotes() {
        let comments = PassageComments()
        let long = String(repeating: "😀abc", count: 100)
        comments.items = [item("one"), item("two"), item(long, "Third")]
        comments.remove(comments.items[1].id)
        #expect(comments.items.count == 2)
        #expect(comments.items[1].preview.hasSuffix("…"))
        #expect(comments.items[1].preview.count == 161)
        #expect(PromptText.commenting("", comments: comments.items) == "> one\n\n> " + long + "\n\nThird")
    }

    @Test func noCommentsLeavesPromptUntouched() {
        #expect(PromptText.commenting(" original\n", comments: []) == " original\n")
    }

    @Test func windowsAndOldMacNewlinesAreQuoted() {
        #expect(PromptText.commenting("", comments: [item("a\r\nb\rc")]) == "> a\n> b\n> c")
    }
    @Test func emptyQuotesAreDroppedAndNestedQuotesEscaped() {
        #expect(PromptText.commenting("Own text", comments: [item(" \n\t", "Ignored")]) == "Own text")
        #expect(PromptText.commenting("", comments: [item("> nested  \n  > indented\t", "Why")])
                == "> \\> nested\n>   \\> indented\n\nWhy")
    }

    @Test func codeUsesAFenceLongerThanItsContents() {
        var code = item("  x\n```\n> y", "Why?")
        code.isCode = true
        #expect(PromptText.commenting("", comments: [code]) == "> ````\n>   x\n> ```\n> > y\n> ````\n\nWhy?")
    }

    @Test func attachmentCharactersDoNotBecomeQuotes() {
        let text = NSMutableAttributedString(string: "a\u{FFFC} b")
        #expect(text.passageQuote(NSRange(location: 0, length: 4)) == "a b")
        #expect(!text.hasPassage(NSRange(location: 1, length: 1)))
        text.addAttribute(.copiedAs, value: "[Image #1]", range: NSRange(location: 1, length: 1))
        #expect(text.passageQuote(NSRange(location: 0, length: 4)) == "a[Image #1] b")
    }

}
