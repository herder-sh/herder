import AVFoundation
import Foundation
import Herder
import ImageIO
@testable import HerderKit
import Testing

private func item(_ id: String, _ body: ItemBody, turn: String = "t1") -> EventBody {
    .itemAdded(item: Item(agentMessage: nil, parentCallId: nil, id: id, turnId: turn, body: body))
}

private func published(_ name: String, url: String? = "https://krowk.com/a/art_1",
                       expiresAt: String? = "2026-10-11T17:57:01.233Z") -> EventBody {
    .artifactPublished(title: "Settings screen",
                       attachment: Attachment(attachmentId: "01ART", mediaType: "application/octet-stream", size: 3,
                                              name: name),
                       version: nil, url: url, expiresAt: expiresAt)
}

struct ArtifactTests {
    @Test func aPublishedArtifactGetsItsOwnCardBetweenTheQuietToolRuns() {
        var script = Script()
        let model = script.model([
            created(), .turnStarted(turnId: "t1"),
            item("c1", .toolCall(name: "Bash", input: #"{"command":"ls"}"#)),
            item("c2", .toolCall(name: "mcp__herder__publish", input: #"{"title":"Settings screen","path":"s.png"}"#)),
            published("settings.png"),
            item("r2", .toolResult(callId: "c2", output: #"{"url":"https://krowk.com/a/art_1"}"#, isError: false)),
            item("c3", .toolCall(name: "Read", input: #"{"file_path":"a.rs"}"#)),
            .turnCompleted(turnId: "t1", usage: nil),
        ])
        let blocks = Transcript.blocks(model)
        guard blocks.count == 3, case .tools(_, let before) = blocks[0], case .artifact(let artifact, _) = blocks[1],
              case .tools(_, let after) = blocks[2] else {
            Issue.record("unexpected blocks: \(blocks)")
            return
        }
        #expect(before.map(\.name) == ["Bash", "mcp__herder__publish"])
        #expect(after.map(\.name) == ["Read"])
        #expect(artifact.title == "Settings screen")
        #expect(artifact.kind == .image)
        #expect(artifact.url == URL(string: "https://krowk.com/a/art_1"))
        // It stays in view once the turn's work folds away.
        #expect(Transcript.collapsed(model).contains { if case .artifact = $0 { true } else { false } })
    }

    @Test func rendersByTheFileNamesExtension() {
        let kinds: [(String, Artifact.Kind)] = [
            ("shot.PNG", .image), ("flow.mov", .video), ("report.html", .page), ("spec.pdf", .pdf),
            ("test.log", .text), ("diff.patch", .text), ("main.rs", .text), ("bundle.zip", .file),
            ("Card.tsx", .page), ("chart.JSX", .page), ("notes.md", .page), ("plan.markdown", .page),
            ("app.ts", .text),
        ]
        for (name, kind) in kinds {
            guard case .artifactPublished(let title, let attachment, _, let url, let expiresAt, _) = published(name) else { continue }
            let artifact = Artifact(id: 1, title: title, attachment: attachment, url: url, expiresAt: expiresAt)
            #expect(artifact.kind == kind, "\(name)")
            #expect(artifact.rendered == ["Card.tsx", "chart.JSX", "notes.md", "plan.markdown"].contains(name), "\(name)")
        }
    }

    /// The card and viewer show a React or Markdown artifact's page as its machine renders it,
    /// never its source; a page of HTML as it is.
    @MainActor @Test func showsTheRenderedPageOfAReactArtifact() throws {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            Issue.record("no profile")
            return
        }
        let artifact = { (id: String, name: String) in
            Artifact(id: 1, title: "Card", attachment: Attachment(attachmentId: id, mediaType: "application/octet-stream",
                                                                  size: 3, name: name), url: nil, expiresAt: nil)
        }
        let react = artifact("01TSX", "Card.tsx")
        let source = Data("export default () => <p/>".utf8)
        fleet.setAttachmentForTesting("01TSX", source)
        #expect(react.page(in: fleet) == nil)
        let rendered = Data("<!doctype html><div id=\"root\"></div>".utf8)
        fleet.setPreviewForTesting("01TSX", rendered)
        #expect(react.page(in: fleet) == rendered)

        let html = Data("<p>as is</p>".utf8)
        fleet.setAttachmentForTesting("01HTML", html)
        #expect(artifact("01HTML", "page.html").page(in: fleet) == html)
    }

    @Test func offersTheLinkUntilItExpires() {
        let attachment = Attachment(attachmentId: "a", mediaType: "application/octet-stream", size: 1, name: "a.png")
        let live = Artifact(id: 1, title: "t", attachment: attachment, url: "https://krowk.com/a/1",
                            expiresAt: "2026-10-11T12:00:00Z")
        let before = Timestamp.date("2026-10-11T11:59:00Z")!
        let after = Timestamp.date("2026-10-11T12:00:01Z")!
        #expect(live.link(at: before) == URL(string: "https://krowk.com/a/1"))
        #expect(live.link(at: after) == nil)
        let forever = Artifact(id: 2, title: "t", attachment: attachment, url: "https://krowk.com/a/2", expiresAt: nil)
        #expect(forever.link(at: after) != nil)
        let privately = Artifact(id: 3, title: "t", attachment: attachment, url: nil, expiresAt: nil)
        #expect(privately.link(at: before) == nil)
    }

    @Test func theCardCopiesOnlyALiveLink() {
        let attachment = Attachment(attachmentId: "a", mediaType: "application/octet-stream", size: 1, name: "a.png")
        let now = Timestamp.date("2026-10-11T11:59:00Z")!
        let shared = Artifact(id: 1, title: "t", attachment: attachment, url: "https://krowk.com/a/1",
                               expiresAt: "2026-10-11T12:00:00Z")
        let privately = Artifact(id: 2, title: "t", attachment: attachment, url: nil, expiresAt: nil)
        let expired = Artifact(id: 3, title: "t", attachment: attachment, url: "https://krowk.com/a/3",
                               expiresAt: "2026-10-11T11:00:00Z")
        #expect(shared.actions(at: now, opensFiles: false) == [.open, .download, .copyLink, .browser])
        #expect(privately.actions(at: now, opensFiles: false) == [.open, .download])
        #expect(expired.actions(at: now, opensFiles: false) == [.open, .download])
        // The Mac opens the file itself in the browser.
        #expect(privately.actions(at: now, opensFiles: true) == [.open, .download, .browser])
        #expect(expired.actions(at: now, opensFiles: true) == [.open, .download, .browser])
    }

    @Test func theBrowserGetsARenderedPageAsHTMLNeverItsSource() throws {
        // A .tsx copy would open in the editor its type opens in; its page is HTML.
        let react = Artifact(id: 1, title: "t",
                             attachment: Attachment(attachmentId: UUID().uuidString, mediaType: "application/octet-stream",
                                                    size: 1, name: "Report.tsx"),
                             url: nil, expiresAt: nil)
        let page = try react.browserFile(Data("<p>page</p>".utf8))
        #expect(page.lastPathComponent == "Report.tsx.html")
        #expect(try Data(contentsOf: page) == Data("<p>page</p>".utf8))
        let image = Artifact(id: 2, title: "t",
                             attachment: Attachment(attachmentId: UUID().uuidString, mediaType: "application/octet-stream",
                                                    size: 1, name: "shot.png"),
                             url: nil, expiresAt: nil)
        #expect(try image.browserFile(Data()).lastPathComponent == "shot.png")
    }

    @Test func downloadNumbersACopyRatherThanOverwrite() throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        let attachment = Attachment(attachmentId: "a", mediaType: "application/octet-stream", size: 1, name: "icon.png")
        let artifact = Artifact(id: 1, title: "t", attachment: attachment, url: nil, expiresAt: nil)
        #expect(artifact.download(in: folder).lastPathComponent == "icon.png")
        try Data().write(to: folder.appendingPathComponent("icon.png"))
        try Data().write(to: folder.appendingPathComponent("icon 2.png"))
        #expect(artifact.download(in: folder).lastPathComponent == "icon 3.png")
    }

    @Test func thePolicyComesFirstAfterTheDoctype() {
        let page = SandboxedPage.wrapped("\n<!DOCTYPE html><html><body>hi</body></html>")
        #expect(page.hasPrefix("<!DOCTYPE html>\n<meta http-equiv=\"Content-Security-Policy\""))
        #expect(page.hasSuffix("<html><body>hi</body></html>"))
        #expect(SandboxedPage.wrapped("<p>hi</p>").hasPrefix("<meta http-equiv=\"Content-Security-Policy\""))
        #expect(SandboxedPage.policy.hasPrefix("default-src 'none';"))
    }

    @Test func saysItsTypeAndSize() {
        let attachment = Attachment(attachmentId: "a", mediaType: "application/octet-stream", size: 24_576,
                                    name: "mockup.html")
        let artifact = Artifact(id: 1, title: "t", attachment: attachment, url: nil, expiresAt: nil)
        #expect(artifact.summary == "HTML · 25 KB")
        #expect(artifact.language == "html")
    }

    @Test func readsThePagesDeclaredViewport() {
        #expect(PageLayout.declared("<p>no head</p>") == nil)
        #expect(PageLayout.declared(#"<meta name="viewport" content="width=device-width, initial-scale=1">"#) == .device)
        #expect(PageLayout.declared(#"<META NAME=viewport CONTENT="initial-scale=1">"#) == .device)
        #expect(PageLayout.declared(#"<meta content="width=1024" name="viewport">"#) == .fixed(1024))
        #expect(PageLayout.declared(#"<meta charset="utf-8"><meta name='viewport' content='width = 1440'>"#) == .fixed(1440))
    }

    @Test func aPageWithoutAViewportLaysOutAtDesktopWidth() {
        let page = SandboxedPage.wrapped("<!doctype html><p>hi</p>")
        #expect(page.contains(#"<meta name="viewport" id="herder-viewport" content="width=1280">"#))
        // A page's own viewport stands.
        let own = SandboxedPage.wrapped(#"<meta name="viewport" content="width=device-width"><p>hi</p>"#)
        #expect(!own.contains("width=1280"))
    }

    @Test func fitsTheLayoutWidthOrTheWiderContentAcrossTheView() {
        // No viewport: 1280 wide, shrunk to a 640 pt view.
        #expect(PageLayout.width(nil, view: 640, content: 0) == 1280)
        #expect(PageLayout.fit(view: 640, width: 1280) == 0.5)
        // A 1440 px table overflows the 1280 layout: the fit shows all of it.
        let wide = PageLayout.width(nil, view: 900, content: 1440)
        #expect(wide == 1440)
        #expect(PageLayout.fit(view: 900, width: wide) == 0.625)
        // A responsive page lays out at the view's width, at actual size.
        #expect(PageLayout.width(.device, view: 390, content: 390) == 390)
        #expect(PageLayout.fit(view: 390, width: 390) == 1)
        // A view wider than the page never blows it up.
        #expect(PageLayout.width(.fixed(800), view: 1600, content: 800) == 800)
        #expect(PageLayout.fit(view: 1600, width: 800) == 1)
        #expect(PageLayout.fit(view: 0, width: 800) == 1)
    }

    @Test func zoomsByLevelsNeverBelowFit() {
        #expect(Zoom.fit.scale(fit: 0.4) == 0.4)
        #expect(Zoom.scale(1).scale(fit: 0.4) == 1)
        #expect(Zoom.scale(0.25).scale(fit: 0.4) == 0.4)
        #expect(Zoom.scale(9).scale(fit: 0.4) == 4)
        #expect(Zoom.larger(than: 0.4) == .scale(0.5))
        #expect(Zoom.larger(than: 1) == .scale(1.1))
        #expect(Zoom.smaller(than: 1) == .scale(0.9))
        #expect(Zoom.smaller(than: 0.62) == .scale(0.5))
        #expect(Zoom.larger(than: 4) == .scale(4))
        #expect(Zoom.smaller(than: 0.1) == .scale(0.1))
    }

    /// Each publish of one artifact carries its version; the viewer steps through each artifact
    /// once, at its newest version, where that was published, and lists its versions oldest first.
    @Test func versionsOfOneArtifactGroupAndTheNewestStands() {
        func publish(_ id: String, _ version: String?) -> EventBody {
            .artifactPublished(title: id, attachment: Attachment(attachmentId: id, mediaType: "image/png", size: 3,
                                                                 name: "\(id).png"),
                               version: version.map { ArtifactVersion(artifactId: "art-signup", versionId: $0,
                                                                      baseVersionId: nil) },
                               url: nil, expiresAt: nil)
        }
        var script = Script()
        let model = script.model([
            created(), publish("v1", "v1"), publish("icon", nil), publish("v2", "v2"), publish("chart", nil),
            publish("v3", "v3"),
        ])
        let artifacts = model.artifacts
        #expect(artifacts.map(\.version?.versionId) == ["v1", nil, "v2", nil, "v3"])
        #expect(artifacts.newest.map(\.title) == ["icon", "chart", "v3"])
        #expect(model.versions(of: artifacts[0]).map(\.title) == ["v1", "v2", "v3"])
        #expect(model.versions(of: artifacts[1]).map(\.title) == ["icon"])
        // The transcript hands each artifact's block its versions.
        let versions = Transcript.blocks(model).compactMap { block -> [String]? in
            if case .artifact(_, let versions) = block { versions.map(\.title) } else { nil }
        }
        #expect(versions == [["v1", "v2", "v3"], ["icon"], ["v1", "v2", "v3"], ["chart"], ["v1", "v2", "v3"]])
    }

    /// A picture shows at its natural size, never wider than its column nor taller than the cap;
    /// a very tall one keeps a readable width and shows its top.
    @Test func anInlinePictureKeepsItsAspectWithinTheColumnAndTheCap() {
        let cap = PictureLayout.maxHeight
        // A wide composite fills the column at its aspect.
        let wide = PictureLayout.size(natural: CGSize(width: 2400, height: 820), width: 680)
        #expect(wide.width == 680 && abs(wide.height - 680 * 820 / 2400) < 0.01)
        // A small one is not upscaled.
        #expect(PictureLayout.size(natural: CGSize(width: 128, height: 128), width: 680) == CGSize(width: 128, height: 128))
        // A phone screenshot shows whole, at the cap's height.
        let phone = PictureLayout.size(natural: CGSize(width: 1170, height: 2532), width: 680)
        #expect(phone.height == cap && abs(phone.width - cap * 1170 / 2532) < 0.01)
        // A full-page screenshot keeps the narrowest readable width and is cropped at the cap.
        #expect(PictureLayout.size(natural: CGSize(width: 1440, height: 8000), width: 680)
            == CGSize(width: cap / PictureLayout.tallest, height: cap))
    }

    /// A page's preview shows a short page whole and a long one as a 4:3 screen of the column,
    /// up to the pictures' cap; before it measures, a placeholder's height.
    @Test func aPagePreviewShowsItsFirstScreen() {
        #expect(PageLayout.previewHeight(nil, width: 680) == 160)
        #expect(PageLayout.previewHeight(200, width: 680) == 200)
        #expect(PageLayout.previewHeight(2000, width: 680) == PictureLayout.maxHeight)
        #expect(PageLayout.previewHeight(2000, width: 358) == CGFloat(358) * 3 / 4)
    }

    /// A picture's size in points follows the resolution it declares: a 2x screenshot saved at
    /// 144 dpi shows at half its pixels; one that declares none, at its pixels.
    @Test func aPictureShowsAtTheSizeItsResolutionSays() throws {
        func png(dpi: Double?) throws -> Data {
            let context = try #require(CGContext(data: nil, width: 200, height: 100, bitsPerComponent: 8, bytesPerRow: 0,
                                                 space: CGColorSpaceCreateDeviceRGB(),
                                                 bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
            let image = try #require(context.makeImage())
            let data = NSMutableData()
            let destination = try #require(CGImageDestinationCreateWithData(data, "public.png" as CFString, 1, nil))
            let properties = dpi.map { [kCGImagePropertyDPIWidth: $0, kCGImagePropertyDPIHeight: $0] as CFDictionary }
            CGImageDestinationAddImage(destination, image, properties)
            #expect(CGImageDestinationFinalize(destination))
            return data as Data
        }
        #expect(Artifact.pictureSize(try png(dpi: 144)) == CGSize(width: 100, height: 50))
        #expect(Artifact.pictureSize(try png(dpi: nil)) == CGSize(width: 200, height: 100))
        #expect(Artifact.pictureSize(Data("not a picture".utf8)) == nil)
    }

    /// A recording shows at the frame size it plays at: a portrait one recorded sideways and
    /// turned by its track is taller than wide.
    @Test func aRecordingShowsAtTheSizeItPlaysAt() async throws {
        let file = FileManager.default.temporaryDirectory.appendingPathComponent("\(UUID().uuidString).mov")
        defer { try? FileManager.default.removeItem(at: file) }
        let writer = try AVAssetWriter(outputURL: file, fileType: .mov)
        let input = AVAssetWriterInput(mediaType: .video, outputSettings: [
            AVVideoCodecKey: AVVideoCodecType.h264, AVVideoWidthKey: 640, AVVideoHeightKey: 360,
        ])
        input.transform = CGAffineTransform(rotationAngle: .pi / 2)
        let frames = AVAssetWriterInputPixelBufferAdaptor(assetWriterInput: input, sourcePixelBufferAttributes: [
            kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA,
            kCVPixelBufferWidthKey as String: 640, kCVPixelBufferHeightKey as String: 360,
        ])
        writer.add(input)
        #expect(writer.startWriting())
        writer.startSession(atSourceTime: .zero)
        for index in 0..<3 {
            while !input.isReadyForMoreMediaData { try await Task.sleep(for: .milliseconds(10)) }
            var buffer: CVPixelBuffer?
            CVPixelBufferPoolCreatePixelBuffer(nil, try #require(frames.pixelBufferPool), &buffer)
            #expect(frames.append(try #require(buffer), withPresentationTime: CMTime(value: CMTimeValue(index), timescale: 10)))
        }
        input.markAsFinished()
        await writer.finishWriting()
        let size = try #require(await Artifact.videoSize(file))
        #expect(abs(size.width - 360) < 0.5 && abs(size.height - 640) < 0.5)
    }
}
