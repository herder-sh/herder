import Foundation
import Herder
@testable import HerderKit
import Testing

@MainActor
struct PromptDraftsTests {
    let directory = FileManager.default.temporaryDirectory.appendingPathComponent("drafts-\(UUID().uuidString)", isDirectory: true)
    let drafts: PromptDrafts

    init() { drafts = PromptDrafts(directory: directory) }

    @Test func aDraftIsKeptPerProjectWithItsImages() {
        let image = Herder.Image(mediaType: "image/png", data: Data([1, 2, 3]))
        drafts.save(.init(text: "fix [Image #1]", images: [image]), for: "github.com/acme/app")
        drafts.save(.init(text: "other", images: []), for: "/Users/me/repo")
        let kept = drafts.load("github.com/acme/app")
        #expect(kept?.text == "fix [Image #1]")
        #expect(kept?.herderImages == [image])
        #expect(drafts.load("/Users/me/repo")?.text == "other")
        #expect(drafts.load("github.com/acme/web") == nil)
    }

    @Test func aDraftKeepsItsFilesAndIsKeptForThemAlone() {
        let file = PromptFile(name: "report.xlsx", data: Data([4, 5]))
        drafts.save(.init(text: "", images: [], files: [file]), for: "p")
        #expect(drafts.load("p")?.promptFiles == [file])
        drafts.save(.init(text: "", images: []), for: "p")
        #expect(drafts.load("p") == nil)
    }

    @Test func anEmptiedDraftIsForgotten() {
        drafts.save(.init(text: "half a thought", images: []), for: "p")
        drafts.save(.init(text: "  \n", images: []), for: "p")
        #expect(drafts.load("p") == nil)
    }

    @Test func eachSessionKeepsItsOwnDraft() {
        let one = SessionKey(hostId: "mac", sessionId: "s1")
        let two = SessionKey(hostId: "mac", sessionId: "s2")
        drafts.save(.init(text: "for one", images: []), for: PromptDrafts.key(one))
        drafts.save(.init(text: "for two", images: []), for: PromptDrafts.key(two))
        #expect(drafts.load(PromptDrafts.key(one))?.text == "for one")
        #expect(drafts.load(PromptDrafts.key(two))?.text == "for two")
        #expect(drafts.load(PromptDrafts.key(SessionKey(hostId: "linux", sessionId: "s1"))) == nil)
    }

    /// What is written to the person's agent is no new session: no list has a row for it, and
    /// nothing done to the drafts touches it, also after a restart.
    @Test func theAgentsUnsentMessageIsKeptApartFromTheDrafts() {
        func rows(_ drafts: PromptDrafts) -> [String] {
            DraftRows.cards(open: nil, typed: TypedPrompt(), unsent: drafts.unsent, sent: []) { _ in true }.map(\.text)
        }
        drafts.save(.init(text: "How is the rollout", images: []), for: PromptDrafts.agentKey)
        let chat = Draft(hostId: "mac"), other = Draft(hostId: "mac")
        drafts.save(.init(text: "What is a monad?", images: [], draft: chat), for: chat.key)
        drafts.save(.init(text: "Name this app", images: [], draft: other), for: other.key)
        #expect(Set(rows(drafts)) == ["What is a monad?", "Name this app"])

        let restarted = PromptDrafts(directory: directory)
        #expect(Set(rows(restarted)) == ["What is a monad?", "Name this app"])
        #expect(restarted.sent.isEmpty)
        #expect(restarted.load(PromptDrafts.agentKey)?.text == "How is the rollout")
        restarted.drop(chat)
        restarted.placed(restarted.hold(.init(text: "Name this app", images: []), from: other, for: "mac"))
        restarted.save(.init(text: "", images: []), for: other.key)
        // An open session that turns out to be the agent's brings what was typed in it.
        let session = PromptDrafts.key(SessionKey(hostId: "mac", sessionId: "s1"))
        _ = restarted.carry(.init(text: "and the fix?", images: []), from: session, to: PromptDrafts.agentKey)

        let again = PromptDrafts(directory: directory)
        #expect(rows(again).isEmpty)
        #expect(again.sent.isEmpty)
        #expect(again.load(PromptDrafts.agentKey)?.text == "How is the rollout\n\nand the fix?")
    }

    /// Words said to the agent that could not be sent go after its unsent message, with what is
    /// attached to it: no new session's draft, and none of those is touched.
    @Test func wordsForTheAgentJoinItsUnsentMessageAlone() {
        let image = Herder.Image(mediaType: "image/png", data: Data([1, 2, 3]))
        let file = PromptFile(name: "report.xlsx", data: Data([4, 5]))
        let choices = PromptDrafts.Content.Choices(best: false, provider: "codex", model: "gpt", accountId: "work", mode: "ask")
        let chat = Draft(hostId: "mac")
        drafts.save(.init(text: "What is a monad?", images: [], draft: chat, choices: choices), for: chat.key)
        let listed = drafts.unsent
        drafts.save(.init(text: "Look at this", images: [image], files: [file]), for: PromptDrafts.agentKey)
        drafts.append("and merge it.", to: PromptDrafts.agentKey)
        // Also with nothing typed to it before.
        let none = PromptDrafts(directory: temporaryProfile())
        none.append("Merge it.", to: PromptDrafts.agentKey)
        #expect(none.unsent.isEmpty && none.sent.isEmpty)
        #expect(none.load(PromptDrafts.agentKey)?.text == "Merge it.")

        for drafts in [drafts, PromptDrafts(directory: directory)] {
            let kept = drafts.load(PromptDrafts.agentKey)
            #expect(kept?.text == "Look at this and merge it.")
            #expect(kept?.herderImages == [image])
            #expect(kept?.promptFiles == [file])
            #expect(kept?.draft == nil)
            #expect(drafts.unsent == listed)
            #expect(drafts.sent.isEmpty)
        }

        // Arrived after all, they leave it as it was.
        drafts.remove("and merge it.", from: PromptDrafts.agentKey)
        none.remove("Merge it.", from: PromptDrafts.agentKey)
        #expect(drafts.load(PromptDrafts.agentKey)?.text == "Look at this")
        #expect(drafts.load(PromptDrafts.agentKey)?.herderImages == [image])
        #expect(drafts.unsent == listed)
        #expect(none.load(PromptDrafts.agentKey) == nil)
    }

    /// The agent's open composer shows more than what was kept a moment ago: the words go after
    /// that, and nothing typed is lost when it keeps what it shows, as on leaving or quitting.
    @Test func wordsForTheAgentKeepWhatItsOpenComposerShows() {
        let id = UUID()
        var shown = "Look at"
        drafts.save(.init(text: shown, images: []), for: PromptDrafts.agentKey)
        drafts.composer(id, of: PromptDrafts.agentKey) { words, instead, _ in shown = PromptDrafts.putting(words, to: shown, instead: instead) }
        shown += " the release"
        drafts.append("and merge it.", to: PromptDrafts.agentKey)
        #expect(shown == "Look at the release and merge it.")
        drafts.save(.init(text: shown, images: []), for: PromptDrafts.agentKey)
        drafts.composer(id, of: PromptDrafts.agentKey, add: nil)
        #expect(PromptDrafts(directory: directory).load(PromptDrafts.agentKey)?.text == "Look at the release and merge it.")
        #expect(drafts.unsent.isEmpty)
    }

    @Test func aPromptMovesWithItsDraftToAnotherProject() {
        drafts.save(.init(text: "fix the login", images: []), for: "a")
        drafts.move(.init(text: "fix the login", images: []), from: "a", to: "b")
        #expect(drafts.load("a") == nil)
        #expect(drafts.load("b")?.text == "fix the login")
    }

    @Test func movingAnEmptyPromptKeepsTheOtherProjectsDraft() {
        drafts.save(.init(text: "kept", images: []), for: "b")
        drafts.move(.init(text: "", images: []), from: "a", to: "b")
        #expect(drafts.load("b")?.text == "kept")
    }

    /// Several drafts, two of them in one project and two chats, each with its own text,
    /// attachments and choices, also once the app has restarted.
    @Test func everyDraftIsKeptApartAlsoInOneProject() {
        let image = Herder.Image(mediaType: "image/png", data: Data([1, 2, 3]))
        let file = PromptFile(name: "report.xlsx", data: Data([4, 5]))
        let choices = PromptDrafts.Content.Choices(best: false, provider: "codex", model: "gpt", accountId: "work", mode: "ask")
        let first = Draft(hostId: "mac", projectId: "app")
        let second = Draft(hostId: "linux", projectId: "app")
        let chats = [Draft(hostId: "mac"), Draft(hostId: "mac")]
        drafts.save(.init(text: "fix the login", images: [image], draft: first), for: first.key)
        drafts.save(.init(text: "add dark mode", images: [], files: [file], draft: second, choices: choices), for: second.key)
        for (index, chat) in chats.enumerated() {
            drafts.save(.init(text: "chat \(index)", images: [], draft: chat), for: chat.key)
        }
        let reopened = PromptDrafts(directory: directory)
        #expect(reopened.unsent.map(\.draft) == [chats[1], chats[0], second, first])
        #expect(reopened.load(first.key)?.text == "fix the login")
        #expect(reopened.load(first.key)?.herderImages == [image])
        #expect(reopened.load(first.key)?.choices == nil)
        #expect(reopened.load(second.key)?.text == "add dark mode")
        #expect(reopened.load(second.key)?.promptFiles == [file])
        #expect(reopened.load(second.key)?.choices == choices)
        #expect(reopened.load(second.key)?.draft?.hostId == "linux")
        #expect(chats.map { reopened.load($0.key)?.text } == ["chat 0", "chat 1"])
        // Dropping one leaves the rest, for good.
        reopened.drop(second)
        #expect(PromptDrafts(directory: directory).unsent.map(\.draft) == [chats[1], chats[0], first])
    }

    @Test func aDraftKeepsItsPlaceAsItIsOpenedAndWrittenIn() {
        let first = Draft(hostId: "mac", projectId: "app")
        let second = Draft(hostId: "mac", projectId: "app")
        drafts.save(.init(text: "one", images: [], draft: first), for: first.key)
        drafts.save(.init(text: "two", images: [], draft: second), for: second.key)
        drafts.save(.init(text: "one, longer", images: [], draft: first), for: first.key)
        #expect(drafts.unsent.map(\.text) == ["two", "one, longer"])
        #expect(PromptDrafts(directory: directory).unsent.map(\.text) == ["two", "one, longer"])
        // As does one whose send failed, with what was picked in it.
        let choices = PromptDrafts.Content.Choices(best: true, provider: "claude", model: "", accountId: nil, mode: "ask")
        let id = drafts.hold(.init(text: "one, longer", images: [], choices: choices), from: first, for: "mac")
        drafts.save(.init(text: "", images: []), for: first.key)
        #expect(drafts.unsent.map(\.text) == ["two"])
        drafts.putBack(id)
        #expect(drafts.unsent.map(\.text) == ["two", "one, longer"])
        #expect(drafts.load(first.key)?.choices == choices)
    }

    /// A draft kept by a herder that had one a project, whose file has no id or choices.
    @Test func aDraftKeptByAnOlderHerderIsStillListedAndOpens() throws {
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        try Data(#"{"text":"fix the login","images":[],"files":[],"draft":{"hostId":"mac","projectId":"app"}}"#.utf8)
            .write(to: directory.appendingPathComponent("app.json"))
        let reopened = PromptDrafts(directory: directory)
        let old = try #require(reopened.unsent.first?.draft)
        #expect(reopened.unsent.count == 1)
        #expect(reopened.load(old.key)?.text == "fix the login")
        let new = Draft(hostId: "mac", projectId: "app")
        reopened.save(.init(text: "another", images: [], draft: new), for: new.key)
        #expect(PromptDrafts(directory: directory).unsent.map(\.text) == ["another", "fix the login"])
        reopened.save(.init(text: "", images: [], draft: old), for: old.key)
        #expect(PromptDrafts(directory: directory).unsent.map(\.text) == ["another"])
    }

    @Test func movingADraftToAProjectWithOneKeepsBoth() {
        let app = Draft(hostId: "mac", projectId: "app")
        let web = Draft(hostId: "mac", projectId: "web")
        drafts.save(.init(text: "for app", images: [], draft: app), for: app.key)
        drafts.save(.init(text: "for web", images: [], draft: web), for: web.key)
        let moved = Draft(hostId: "mac", projectId: "web")
        drafts.move(.init(text: "for app", images: [], draft: moved), from: app.key, to: moved.key)
        #expect(drafts.unsent.map(\.text) == ["for web", "for app"])
        #expect(drafts.unsent.allSatisfy { $0.draft?.projectId == "web" })
    }

    @Test func aListHasTheDraftsOfItsOwnProjectAlone() {
        let app = Draft(hostId: "mac", projectId: "app")
        let web = Draft(hostId: "mac", projectId: "web")
        let chat = Draft(hostId: "mac")
        for (text, draft) in [("one", app), ("two", web), ("three", chat)] {
            drafts.save(.init(text: text, images: [], draft: draft), for: draft.key)
        }
        func cards(open: Draft?, typed: TypedPrompt = TypedPrompt(), sent: Set<String> = [],
                   _ shows: (Draft) -> Bool) -> [String] {
            DraftRows.cards(open: open, typed: typed, unsent: drafts.unsent, sent: sent, shows: shows).map(\.text)
        }
        // Whichever is open.
        for open in [nil, app, web, chat] {
            #expect(cards(open: open) { $0.projectId == "app" } == ["one"])
            #expect(cards(open: open) { $0.projectId == "web" } == ["two"])
            #expect(cards(open: open, \.isChat) == ["three"])
            #expect(cards(open: open) { !$0.isChat } == ["two", "one"])
        }
        // The open one's row has the text as typed; what was typed in another is not taken for it.
        #expect(cards(open: app, typed: TypedPrompt(key: app.key, text: "one more")) { !$0.isChat } == ["two", "one more"])
        #expect(cards(open: app, typed: TypedPrompt(key: web.key, text: "two more")) { !$0.isChat } == ["two", "one"])
        // An empty one shows while it is open, in its own list, and not beside its own start.
        let empty = Draft(hostId: "mac", projectId: "app")
        #expect(cards(open: empty) { $0.projectId == "app" } == ["", "one"])
        #expect(cards(open: empty) { $0.projectId == "web" } == ["two"])
        #expect(cards(open: empty, sent: [empty.key]) { $0.projectId == "app" } == ["one"])
        #expect(cards(open: nil) { $0.projectId == "app" } == ["one"])
        // A search keeps those whose prompt has it.
        #expect(DraftRows.cards(open: nil, typed: TypedPrompt(), unsent: drafts.unsent, sent: [], query: "TW") { _ in true }
            .map(\.text) == ["two"])
    }

    @Test func newSessionDraftsStayListedTheNewestFirstUntilEmptied() {
        let app = Draft(hostId: "mac", projectId: "app")
        let web = Draft(hostId: "linux", projectId: "web")
        drafts.save(.init(text: "fix the login", images: [], draft: app), for: app.key)
        drafts.save(.init(text: "for a session", images: []), for: PromptDrafts.key(SessionKey(hostId: "mac", sessionId: "s1")))
        drafts.save(.init(text: "add dark mode", images: [], draft: web), for: web.key)
        #expect(drafts.unsent.map(\.draft) == [web, app])
        #expect(PromptDrafts(directory: directory).unsent.map(\.draft) == [web, app])
        drafts.save(.init(text: "", images: [], draft: web), for: web.key)
        #expect(drafts.unsent.map(\.draft) == [app])
    }

    @Test func aDroppedDraftIsNotKeptAgainUntilOpenedAnew() {
        let app = Draft(hostId: "mac", projectId: "app")
        drafts.save(.init(text: "fix the login", images: [], draft: app), for: app.key)
        drafts.drop(app)
        // Leaving the open draft keeps what it shows; dropped, it stays gone.
        drafts.save(.init(text: "fix the login", images: [], draft: app), for: app.key)
        #expect(drafts.unsent.isEmpty)
        #expect(drafts.load(app.key) == nil)
        drafts.save(.init(text: "start over", images: [], draft: app), for: app.key)
        #expect(drafts.load(app.key)?.text == "start over")
    }
    @Test func commentsSurviveSessionSwitchAndRelaunchAndClearOnSend() throws {
        let comment = PassageComment(message: "reply", segment: "0/code", range: NSRange(location: 1, length: 3),
                                     quote: "abc", comment: "Why?", isCode: true)
        let first = drafts.passageComments(for: "first")
        first.items = [comment]
        drafts.save(.init(text: "", images: [], comments: first.items), for: "first")
        #expect(drafts.passageComments(for: "second").items.isEmpty)
        #expect(drafts.passageComments(for: "first") === first)
        let relaunched = PromptDrafts(directory: directory)
        #expect(relaunched.passageComments(for: "first").items == [comment])
        first.items = []
        drafts.save(.init(text: "", images: [], comments: first.items), for: "first")
        #expect(drafts.load("first") == nil)
        #expect(PromptDrafts(directory: directory).passageComments(for: "first").items.isEmpty)
    }

    @Test func whatWasSentToTheBestMachineIsHeldUntilItIsPlaced() {
        let app = Draft(hostId: "mac", projectId: "app")
        let image = Herder.Image(mediaType: "image/png", data: Data([1, 2, 3]))
        let file = PromptFile(name: "report.xlsx", data: Data([4, 5]))
        let id = drafts.hold(.init(text: "fix it", images: [image], files: [file]), from: app, for: "hub")
        drafts.took("pl1", for: id)
        // Neither the draft's own nor one of those unsent, and still there once the app reopens.
        #expect(drafts.load(app.key) == nil)
        let reopened = PromptDrafts(directory: directory)
        #expect(reopened.unsent.isEmpty)
        #expect(reopened.request(of: "pl1")?.id == id)
        #expect(reopened.held(id)?.herderImages == [image])
        reopened.placed(id)
        #expect(PromptDrafts(directory: directory).requests.isEmpty)
        #expect(reopened.load(app.key) == nil)
    }

    @Test func whatIsPutBackKeepsWhatWasWrittenSince() {
        let app = Draft(hostId: "mac", projectId: "app")
        let image = Herder.Image(mediaType: "image/png", data: Data([1, 2, 3]))
        let file = PromptFile(name: "report.xlsx", data: Data([4, 5]))
        let id = drafts.hold(.init(text: "", images: [image], files: [file]), from: app, for: "hub")
        drafts.save(.init(text: "and this", images: [], draft: app), for: app.key)
        drafts.putBack(id)
        #expect(drafts.load(app.key)?.text == "and this")
        #expect(drafts.load(app.key)?.herderImages == [image])
        #expect(drafts.load(app.key)?.promptFiles == [file])
        #expect(drafts.unsent.map(\.draft) == [app])
        #expect(drafts.requests.isEmpty)
        #expect(drafts.returned[app.key] == 1)
        // With nothing held, the draft stays as it is.
        drafts.putBack(id)
        #expect(drafts.load(app.key)?.text == "and this")
        #expect(drafts.returned[app.key] == 1)
    }

    @Test func aDraftSentTwiceHoldsBoth() {
        let app = Draft(hostId: "mac", projectId: "app")
        let image = Herder.Image(mediaType: "image/png", data: Data([1, 2, 3]))
        let first = drafts.hold(.init(text: "first", images: [image]), from: app, for: "hub")
        let second = drafts.hold(.init(text: "second", images: []), from: app, for: "hub")
        drafts.took("pl1", for: first)
        drafts.took("pl2", for: second)
        #expect(PromptDrafts(directory: directory).requests.count == 2)
        drafts.putBack(first)
        #expect(drafts.load(app.key)?.text == "first")
        #expect(drafts.load(app.key)?.herderImages == [image])
        #expect(drafts.held(second)?.text == "second")
        #expect(drafts.holdsAny(from: app.key))
    }

    @Test func aRefusedFirstPromptIsOnDiskUntilItsSessionIsDoneWithIt() {
        let app = Draft(hostId: "mac", projectId: "app")
        let id = drafts.hold(.init(text: "fix it", images: []), from: app, for: "mac")
        drafts.shelve(id)
        #expect(drafts.sent.isEmpty && drafts.unsent.isEmpty)
        #expect(PromptDrafts(directory: directory).held(id)?.text == "fix it")
        drafts.placed(id)
        #expect(PromptDrafts(directory: directory).sent.isEmpty)
    }

    @Test func whatCannotBeWrittenIsKeptWhileTheAppRuns() throws {
        // A file where the folder would go, so nothing can be written in it.
        try Data().write(to: directory)
        let app = Draft(hostId: "mac", projectId: "app")
        let id = drafts.hold(.init(text: "fix it", images: []), from: app, for: "hub")
        drafts.took("pl1", for: id)
        #expect(drafts.request(of: "pl1")?.id == id)
        drafts.putBack(id)
        #expect(drafts.requests.isEmpty)
        #expect(drafts.load(app.key)?.text == "fix it")
    }

    @Test func whatIsPutBackStaysOnDiskUntilItsDraftIsWritten() throws {
        let app = Draft(hostId: "mac", projectId: "app", token: "one")
        let id = drafts.hold(.init(text: "fix it", images: []), from: app, for: "hub")
        // A folder where the draft's file would go, so only the draft can't be written.
        try FileManager.default.createDirectory(at: directory.appendingPathComponent("one.json/x"),
                                                withIntermediateDirectories: true)
        drafts.putBack(id)
        #expect(drafts.requests.isEmpty)
        #expect(drafts.load(app.key)?.text == "fix it")
        #expect(PromptDrafts(directory: directory).held(id)?.text == "fix it")
    }
}
