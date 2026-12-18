import Herder
@testable import HerderKit
import Testing

private var deploy: SessionSkill {
    SessionSkill(name: "deploy", description: "Deploy the app to staging.", source: .project, path: ".claude/skills/deploy")
}
private var review: SessionSkill {
    SessionSkill(name: "review-pr", description: "Review a pull request.", source: .library, path: nil)
}
private var release: SessionSkill {
    SessionSkill(name: "release-notes", description: "Write release notes.", source: .library, path: nil)
}

struct SkillMentionTests {
    @Test func aDollarStartingTheLastWordOpensTheQuery() {
        #expect(SkillMention.query(in: "$") == "")
        #expect(SkillMention.query(in: "Then $re") == "re")
        #expect(SkillMention.query(in: "line\n$dep") == "dep")
        #expect(SkillMention.query(in: "$deploy ") == nil)
        #expect(SkillMention.query(in: "costs 5$") == nil)
        #expect(SkillMention.query(in: "$HOME") == nil)
        #expect(SkillMention.query(in: "") == nil)
    }

    @Test func namesStartingWithTheQueryComeFirst() {
        let skills = [review, deploy, release]
        #expect(SkillMention.matches("", in: skills).map(\.name) == ["deploy", "release-notes", "review-pr"])
        #expect(SkillMention.matches("re", in: skills).map(\.name) == ["release-notes", "review-pr"])
        #expect(SkillMention.matches("e", in: skills).map(\.name) == ["deploy", "release-notes", "review-pr"])
        #expect(SkillMention.matches("pr", in: skills).map(\.name) == ["review-pr"])
        #expect(SkillMention.matches("zzz", in: skills).isEmpty)
    }

    @Test func aProjectSkillHidesTheLibrarySkillOfItsName() {
        let library = SessionSkill(name: "deploy", description: "Library deploy.", source: .library, path: nil)
        #expect(SkillMention.matches("", in: [library, deploy]) == [deploy])
    }

    @Test func choosingCompletesTheMention() {
        #expect(SkillMention.complete("$", with: "deploy").text == "$deploy ")
        #expect(SkillMention.complete("Please $dep", with: "deploy").text == "Please $deploy ")
        #expect(SkillMention.complete("no mention", with: "deploy").text == "no mention")
    }

    /// The iPhone's case: back in a session whose draft was kept, the caret is at the start of
    /// the draft, and a `$` typed there went unseen, as only the end of the text was read.
    @Test func aDollarAtTheCaretBeforeTheDraftOpensTheQuery() {
        #expect(SkillMention.query(in: "$Review this", caret: 1) == "")
        #expect(SkillMention.query(in: "$Review this") == nil)
        #expect(SkillMention.query(in: "Fix $re the bug", caret: 7) == "re")
        #expect(SkillMention.query(in: "Fix $re the bug", caret: 6) == "r")
        #expect(SkillMention.query(in: "Fix $re the bug", caret: 3) == nil)
        #expect(SkillMention.query(in: "$🙂 $de", caret: 7) == "de")
    }

    @Test func choosingAtTheCaretCompletesTheMentionThereAndPutsTheCaretAfterIt() {
        let first = SkillMention.complete("$Review this", with: "review-pr", caret: 1)
        #expect(first.text == "$review-pr Review this")
        #expect(first.caret == 11)
        let mid = SkillMention.complete("Fix $re\nthe bug", with: "release-notes", caret: 7)
        #expect(mid.text == "Fix $release-notes\nthe bug")
        #expect(mid.caret == 19)
        let end = SkillMention.complete("Please $dep", with: "deploy", caret: 11)
        #expect(end == ("Please $deploy ", 15))
    }

    @Test func theSessionsSkillsAreMarkersAndOthersAreText() {
        let text = "$deploy then [Image #1] $review-pr, not $deployed nor a$deploy nor $HOME"
        let tokens = PromptText.tokens(in: text, skills: ["deploy", "review-pr"])
        #expect(tokens.map(\.token.marker) == ["$deploy", "[Image #1]", "$review-pr"])
        #expect(tokens.map { String(text[$0.range]) } == ["$deploy", "[Image #1]", "$review-pr"])
        #expect(PromptText.tokens(in: text).map(\.token.marker) == ["[Image #1]"])
    }

    @Test func theChipsAreTheSkillsMentionedInOrder() {
        let text = "$review-pr first, then $deploy, then $review-pr again and $unknown"
        #expect(SkillMention.mentioned(in: text, skills: [deploy, review]) == [review, deploy])
    }

    @Test func removingAChipRemovesEachMention() {
        #expect(SkillMention.remove("deploy", from: "$deploy now, $deploy again") == "now, again")
        #expect(SkillMention.remove("deploy", from: "Ship $deploy") == "Ship ")
        #expect(SkillMention.remove("deploy", from: "$deployed") == "$deployed")
    }
}
