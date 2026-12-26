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

    @Test func newSessionDraftsStayListedTheLastWrittenFirstUntilEmptied() {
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
        let app = Draft(hostId: "mac", projectId: "app")
        let id = drafts.hold(.init(text: "fix it", images: []), from: app, for: "hub")
        // A folder where the draft's file would go, so only the draft can't be written.
        try FileManager.default.createDirectory(at: directory.appendingPathComponent("app.json/x"),
                                                withIntermediateDirectories: true)
        drafts.putBack(id)
        #expect(drafts.requests.isEmpty)
        #expect(drafts.load(app.key)?.text == "fix it")
        #expect(PromptDrafts(directory: directory).held(id)?.text == "fix it")
    }
}
