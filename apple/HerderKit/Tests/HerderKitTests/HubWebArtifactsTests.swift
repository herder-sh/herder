import Foundation
import Herder
@testable import HerderKit
import Testing

/// A hub's web artifacts, as the fake answers for them: it records what it is sent, keeps
/// the settings it is given unless `refusal` is set, and lists `published`.
@MainActor final class FakeWebArtifactsHub {
    var sent: [CommandBody] = []
    var settings = WebArtifactSettings(enabled: true, listen: "127.0.0.1:8080", publicUrl: "https://artifacts.example.com",
                                       retentionDays: 365,
                                       storage: .s3(bucket: "herder-artifacts", endpoint: "https://0123.r2.cloudflarestorage.com",
                                                    region: "auto", pathStyle: true))
    var deployment = false
    var storageKeys = true
    var refusal: String?
    var published = [
        PublishedArtifact(artifactId: "art-plan", title: "Quarterly plan", url: "https://artifacts.example.com/a/art-plan",
                          latestVersionId: "ver-3", versions: 3, updatedAt: "2026-10-29T10:00:00Z"),
        PublishedArtifact(artifactId: "art-latency", title: "Latency by region",
                          url: "https://artifacts.example.com/a/art-latency", latestVersionId: "ver-1", versions: 1,
                          updatedAt: "2026-10-27T10:00:00Z"),
    ]
    var check = WebArtifactsCheck(
        https: WebArtifactsProbe(ok: true, message: "https://artifacts.example.com reaches this hub over HTTPS"),
        storage: WebArtifactsProbe(ok: false, message: "storage refused the hub's keys: they need to read, write and delete"))

    func model() -> HubWebArtifacts {
        HubWebArtifacts(hub: "h-hub") { [self] command in
            sent.append(command)
            switch command {
            case .getWebArtifacts:
                return web
            case .setWebArtifacts(let settings):
                if let refusal { throw HerderError.Rejected(info: ErrorInfo(code: .badRequest, message: refusal)) }
                self.settings = settings
                return web
            case .checkWebArtifacts:
                return .webArtifactsCheck(check: check)
            case .listPublishedArtifacts:
                return .publishedArtifacts(artifacts: published)
            case .unpublishArtifact(let id):
                published.removeAll { $0.artifactId == id }
                return .applied
            default:
                return .applied
            }
        }
    }

    private var web: CommandResult {
        .webArtifacts(webArtifacts: WebArtifacts(settings: settings, deployment: deployment, storageKeys: storageKeys))
    }
}

@MainActor
struct HubWebArtifactsTests {
    @Test func reloadReadsTheSettingsAndWhatTheHubPublishes() async throws {
        let hub = FakeWebArtifactsHub()
        let web = hub.model()
        await web.reload()
        guard case .loaded(let got) = web.web, case .loaded(let published) = web.published else {
            Issue.record("not loaded")
            return
        }
        #expect(got.settings.publicUrl == "https://artifacts.example.com")
        #expect(got.storageKeys)
        #expect(published.map(\.artifactId) == ["art-plan", "art-latency"])
    }

    @Test func theDraftRoundTripsTheSettingsAndLeavesBlanksOut() throws {
        let hub = FakeWebArtifactsHub()
        var draft = WebArtifactsDraft(hub.settings)
        #expect(draft.bucket && draft.bucketName == "herder-artifacts" && draft.retentionDays == "365")
        #expect(try draft.settings() == hub.settings)
        draft.endpoint = "  "
        draft.retentionDays = ""
        draft.bucket = false
        let settings = try draft.settings()
        #expect(settings.retentionDays == nil)
        #expect(settings.storage == .disk)
        // Back to the bucket, its fields are still there.
        draft.bucket = true
        guard case .s3(let bucket, let endpoint, _, _) = try draft.settings().storage else {
            Issue.record("not a bucket")
            return
        }
        #expect(bucket == "herder-artifacts")
        #expect(endpoint == nil)
    }

    @Test func retentionIsAWholeNumberOfDays() throws {
        var draft = WebArtifactsDraft()
        for bad in ["0", "-1", "a week", "1.5"] {
            draft.retentionDays = bad
            #expect(draft.retentionProblem != nil, "\(bad)")
            #expect(throws: (any Error).self) { try draft.settings() }
        }
        draft.retentionDays = " 30 "
        #expect(draft.retentionProblem == nil)
        #expect(try draft.settings().retentionDays == 30)
    }

    @Test func applyingSendsTheWholeSettingsAndShowsWhatTheHubKept() async throws {
        let hub = FakeWebArtifactsHub()
        let web = hub.model()
        await web.reload()
        var draft = WebArtifactsDraft(hub.settings)
        draft.enabled = false
        try await web.apply(try draft.settings())
        guard case .loaded(let got) = web.web else {
            Issue.record("not loaded")
            return
        }
        #expect(!got.settings.enabled)
        #expect(hub.sent.contains {
            if case .setWebArtifacts(let settings) = $0 { !settings.enabled } else { false }
        })
    }

    @Test func aRefusalKeepsWhatTheHubHad() async throws {
        let hub = FakeWebArtifactsHub()
        hub.refusal = "public_url must start with https://"
        let web = hub.model()
        await web.reload()
        var draft = WebArtifactsDraft(hub.settings)
        draft.publicUrl = "http://artifacts.example.com"
        await #expect(throws: (any Error).self) { try await web.apply(try draft.settings()) }
        guard case .loaded(let got) = web.web else {
            Issue.record("not loaded")
            return
        }
        #expect(got.settings.publicUrl == "https://artifacts.example.com")
    }

    @Test func checksShowEachProbe() async {
        let hub = FakeWebArtifactsHub()
        let web = hub.model()
        #expect(web.check == nil)
        await web.runCheck(hub.settings)
        guard case .loaded(let check) = web.check else {
            Issue.record("not checked")
            return
        }
        #expect(check.https.ok)
        #expect(!check.storage.ok)
    }

    @Test func unpublishingDropsTheArtifactAndListsAgain() async throws {
        let hub = FakeWebArtifactsHub()
        let web = hub.model()
        await web.reload()
        guard case .loaded(let before) = web.published else {
            Issue.record("not listed")
            return
        }
        try await web.unpublish(before[0])
        guard case .loaded(let after) = web.published else {
            Issue.record("not listed")
            return
        }
        #expect(after.map(\.artifactId) == ["art-latency"])
        #expect(hub.sent.contains {
            if case .unpublishArtifact(let id) = $0 { id == "art-plan" } else { false }
        })
    }

    @Test func theUnpublishConfirmationNamesTheArtifactAndTheHub() {
        let hub = FakeWebArtifactsHub()
        let tab = HubWebArtifactsTab(artifacts: hub.model(), hub: "home-hub")
        let asked = tab.unpublishing(hub.published[0])
        #expect(asked.identity == "Quarterly plan")
        #expect(asked.scope == .hub("home-hub"))
        #expect(asked.needsTyping)
        #expect(HubWebArtifactsTab.summary(hub.published[1]).hasPrefix("1 version"))
    }
}
