import AVKit
import Foundation
import Herder
import ImageIO
import PDFKit
import SwiftUI

#if os(iOS)
import UIKit
#else
import AppKit
#endif

/// What an agent published with herder's `publish` tool to show its work: a screenshot, a
/// recording, a page, a log. The thread renders the file, fetched from its machine, and offers
/// the public link, which opens on any device and can be sent to anyone.
struct Artifact: Hashable, Identifiable {
    enum Kind: Hashable { case image, video, page, pdf, text, file }

    /// The event's seq.
    let id: UInt64
    let title: String
    let attachment: Attachment
    /// `nil` when the project keeps its artifacts private.
    let url: URL?
    /// When `url` stops working; `nil` when it never does.
    let expiresAt: Date?
    /// Which artifact this publish is a version of; `nil` for one published once, as its own.
    let version: ArtifactVersion?

    init(id: UInt64, title: String, attachment: Attachment, url: String?, expiresAt: String?,
         version: ArtifactVersion? = nil) {
        self.id = id
        self.title = title
        self.attachment = attachment
        self.url = url.flatMap(URL.init(string:))
        self.expiresAt = expiresAt.flatMap(Timestamp.date)
        self.version = version
    }

    /// Whether `other` is a version of the same artifact as this one, or this very publish.
    func isVersion(of other: Artifact) -> Bool {
        guard let mine = version?.artifactId else { return id == other.id }
        return mine == other.version?.artifactId
    }

    var name: String { attachment.name ?? "artifact" }

    private var pathExtension: String { (name as NSString).pathExtension.lowercased() }

    /// How it renders, by its name's extension, as the daemon picks its media type.
    var kind: Kind {
        switch pathExtension {
        case "png", "jpg", "jpeg", "gif", "webp", "heic": .image
        case "mp4", "m4v", "mov": .video
        case "html", "htm", "svg", "md", "markdown", "tsx", "jsx": .page
        case "pdf": .pdf
        case "txt", "log", "json", "csv", "diff", "patch", "xml", "yaml", "yml", "toml", "swift",
             "rs", "py", "js", "ts", "go", "java", "c", "cpp", "rb", "sh": .text
        default: .file
        }
    }

    /// Whether the page it shows is rendered by its machine, as the hub's viewer previews it
    /// (`Fleet.previews`): React and Markdown. Download still saves the source, and the viewer
    /// shows it as Code.
    var rendered: Bool { ["md", "markdown", "tsx", "jsx"].contains(pathExtension) }

    /// What its page shows, once fetched to `fleet`: the rendered page of a React or Markdown
    /// artifact, the file itself for any other.
    @MainActor func page(in fleet: Fleet) -> Data? {
        let id = attachment.attachmentId
        return rendered ? fleet.previews[id] : fleet.attachments[id]
    }

    /// The language `CodeHighlight` colours a text artifact as: its extension, which it names
    /// languages by; one it doesn't know stays plain.
    var language: String { pathExtension }

    /// What it is and how big, as its header says: "HTML · 24 KB".
    var summary: String {
        let type = pathExtension.isEmpty ? "File" : pathExtension.uppercased()
        return "\(type) · \(ByteCountFormatter.string(fromByteCount: Int64(attachment.size), countStyle: .file))"
    }

    /// The link to offer at `now`: `nil` once it has expired, or when there is none.
    func link(at now: Date) -> URL? {
        guard let url, expiresAt.map({ $0 > now }) ?? true else { return nil }
        return url
    }

    /// What its card offers.
    enum Action: Hashable { case open, download, copyLink, browser }

    /// The card's actions at `now`, in order: Open and Download always, from the file kept with
    /// the session; Copy link while the public link works; Open in browser with the link, or
    /// where the browser opens files (`opensFiles`), with the file.
    func actions(at now: Date, opensFiles: Bool) -> [Action] {
        let live = link(at: now) != nil
        return [.open, .download] + (live ? [.copyLink] : []) + (live || opensFiles ? [.browser] : [])
    }

    /// Where Download saves it in `folder`: its own name, numbered as the Finder numbers copies
    /// ("shot 2.png") when that is taken.
    func download(in folder: URL) -> URL {
        let base = (name as NSString).deletingPathExtension
        var file = folder.appendingPathComponent(name)
        var copy = 2
        while FileManager.default.fileExists(atPath: file.path) {
            let numbered = "\(base) \(copy)"
            file = folder.appendingPathComponent(pathExtension.isEmpty ? numbered
                                                     : "\(numbered).\((name as NSString).pathExtension)")
            copy += 1
        }
        return file
    }

    var symbol: String {
        switch kind {
        case .image: "photo"
        case .video: "play.rectangle"
        case .page: "macwindow"
        case .pdf: "doc.richtext"
        case .text: "doc.text"
        case .file: "doc"
        }
    }

    /// `data` as a file of its own name, for what opens files rather than bytes: the browser, a
    /// player, the share sheet. The same artifact always lands on the same file.
    func file(_ data: Data) throws -> URL { try file(data, named: name) }

    /// What the browser opens of it, from its `page`: a React or Markdown artifact's rendered
    /// page, as its name with `.html` added; any other's own file.
    func browserFile(_ page: Data) throws -> URL {
        try file(page, named: rendered ? "\(name).html" : name)
    }

    private func file(_ data: Data, named name: String) throws -> URL {
        let file = FileManager.default.temporaryDirectory
            .appendingPathComponent("herder-artifacts", isDirectory: true)
            .appendingPathComponent(attachment.attachmentId, isDirectory: true)
            .appendingPathComponent(name)
        try FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        try data.write(to: file)
        return file
    }
}

extension Fleet {
    /// The artifacts `key`'s session published, every version of each, oldest first.
    func artifacts(of key: SessionKey) -> [Artifact] { session(key)?.artifacts ?? [] }

    /// The versions of `artifact` in `key`'s session, oldest first: only itself when it was
    /// published once.
    func versions(of artifact: Artifact, in key: SessionKey) -> [Artifact] {
        session(key)?.versions(of: artifact) ?? [artifact]
    }
}

extension [Artifact] {
    /// Each artifact once, as its newest version, in the order those were published.
    var newest: [Artifact] {
        var seen = Set<String>()
        return Array(reversed().filter { artifact in
            guard let id = artifact.version?.artifactId else { return true }
            return seen.insert(id).inserted
        }.reversed())
    }
}

extension Artifact {
    /// A picture's size in points, from its pixels and the resolution it declares (72 dpi when
    /// it declares none), turned as its orientation says: a 2x screenshot saved at 144 dpi shows
    /// at half its pixels, as the Mac's and iOS's own viewers show it. `nil` when it is no picture.
    static func pictureSize(_ data: Data) -> CGSize? {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil),
              let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
              let width = (properties[kCGImagePropertyPixelWidth] as? NSNumber)?.doubleValue,
              let height = (properties[kCGImagePropertyPixelHeight] as? NSNumber)?.doubleValue,
              width > 0, height > 0 else { return nil }
        func points(_ pixels: Double, _ dpi: CFString) -> Double {
            let dpi = (properties[dpi] as? NSNumber)?.doubleValue ?? 72
            return dpi > 0 ? pixels * 72 / dpi : pixels
        }
        let size = CGSize(width: points(width, kCGImagePropertyDPIWidth), height: points(height, kCGImagePropertyDPIHeight))
        // EXIF orientations 5 to 8 turn the picture a quarter.
        let orientation = (properties[kCGImagePropertyOrientation] as? NSNumber)?.intValue ?? 1
        return (5...8).contains(orientation) ? CGSize(width: size.height, height: size.width) : size
    }

    /// A recording's frame size as it plays, turned as its track says; `nil` without video.
    static func videoSize(_ file: URL) async -> CGSize? {
        guard let track = try? await AVURLAsset(url: file).loadTracks(withMediaType: .video).first,
              let (size, transform) = try? await track.load(.naturalSize, .preferredTransform) else { return nil }
        let turned = CGRect(origin: .zero, size: size).applying(transform).size
        return turned.width > 0 && turned.height > 0 ? CGSize(width: abs(turned.width), height: abs(turned.height)) : nil
    }
}

/// How far a viewer is zoomed: to fit the width, or by a scale of its own (1 is actual size).
enum Zoom: Hashable {
    case fit
    case scale(CGFloat)

    static let levels: [CGFloat] = [0.1, 0.25, 0.33, 0.5, 0.67, 0.75, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2, 2.5, 3, 4]

    /// The scale it shows at, where fitting takes `fit`: never below fit, never above 4×.
    func scale(fit: CGFloat) -> CGFloat {
        switch self {
        case .fit: fit
        case .scale(let scale): min(max(scale, fit), Self.levels[Self.levels.count - 1])
        }
    }

    /// The next level in from `scale`.
    static func larger(than scale: CGFloat) -> Zoom {
        .scale(levels.first { $0 > scale + 0.005 } ?? levels[levels.count - 1])
    }

    /// The next level out from `scale`.
    static func smaller(than scale: CGFloat) -> Zoom {
        .scale(levels.last { $0 < scale - 0.005 } ?? levels[0])
    }
}

/// A zoom the toolbar asks for; each press counts, even of the zoom already asked for, so Fit
/// width fits again after a pinch.
struct ZoomRequest: Equatable {
    var zoom: Zoom = .fit
    var id = 0
}

/// How wide a page lays out, in CSS pixels, and the scale that fits it.
enum PageLayout {
    /// What a page declares its layout width to be.
    enum Declared: Equatable {
        /// `width=device-width`, or a viewport without a width: the view's own width.
        case device
        case fixed(CGFloat)
    }

    /// A page without a viewport is a desktop page: it lays out this wide.
    static let defaultWidth: CGFloat = 1280

    /// `nil` when the page has no viewport meta tag.
    static func declared(_ html: String) -> Declared? {
        guard let meta = html.firstMatch(of: #/(?i)<meta\b[^>]*\bname\s*=\s*["']?viewport\b[^>]*>/#) else { return nil }
        guard let content = meta.output.firstMatch(of: #/(?i)\bcontent\s*=\s*["']([^"']*)["']/#),
              let width = content.output.1.firstMatch(of: #/(?i)\bwidth\s*=\s*([^,;\s]+)/#) else { return .device }
        if let pixels = Double(width.output.1), pixels > 0 { return .fixed(pixels) }
        return .device
    }

    /// The width it lays out at in a view `view` wide: what it declares, else the default, and
    /// wider when its content overflows that (`content`, its measured scroll width).
    static func width(_ declared: Declared?, view: CGFloat, content: CGFloat) -> CGFloat {
        let natural = switch declared ?? .fixed(defaultWidth) {
        case .device: view
        case .fixed(let width): width
        }
        return max(natural, content)
    }

    /// The height a page's preview shows at in a column `width` wide, for a page `height` tall
    /// as it shows there (`nil` until it measures): a short page whole, a longer one as tall as
    /// a 4:3 screen of the column, and never above the pictures' cap.
    static func previewHeight(_ height: CGFloat?, width: CGFloat) -> CGFloat {
        guard let height else { return 160 }
        return min(height, PictureLayout.maxHeight, width * 3 / 4)
    }

    /// Lays a page's preview out at `previewHeight`, from the width it is offered, so it has its
    /// height in the same pass, with nothing to settle after.
    struct Preview: Layout {
        let height: CGFloat?

        func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
            let width = proposal.width ?? 0
            return CGSize(width: width, height: PageLayout.previewHeight(height, width: width))
        }

        func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
            for subview in subviews { subview.place(at: bounds.origin, proposal: ProposedViewSize(bounds.size)) }
        }
    }

    /// The scale that shows `width` whole across `view`: never above actual size.
    static func fit(view: CGFloat, width: CGFloat) -> CGFloat {
        guard view > 0, width > 0 else { return 1 }
        return min(1, view / width)
    }
}

/// An artifact in the thread, as a chat shows a picture: the thing itself across the reading
/// column at its own aspect, then a quiet caption, its title and what it is, with Open and a ⋯
/// menu. No card around it: a picture, a page's first screen, a PDF's first page or a recording
/// gets a hairline and rounded corners of its own; a file the thread can't show is the caption
/// alone, after its glyph. A click on it opens the viewer.
///
/// An artifact published again shows its newest version, with a menu of the others in its
/// caption; each earlier publish stays where it was as one quiet line that opens it.
struct ArtifactBlock: View {
    let artifact: Artifact
    /// Every version of it, oldest first, as the transcript keeps them.
    let versions: [Artifact]
    let fleet: Fleet
    let key: SessionKey
    /// The version picked in the caption's menu; the newest until one is.
    @State private var picked: UInt64?
    #if os(macOS)
    @Environment(\.openWindow) private var openWindow
    #else
    /// The publish the full-screen viewer opened on.
    @State private var viewing: UInt64?
    #endif

    var body: some View {
        Group {
            if let newest = versions.last, newest.id != artifact.id {
                ArtifactEarlier(artifact: artifact, number: (versions.firstIndex(of: artifact) ?? 0) + 1,
                                open: { open(artifact.id) })
            } else {
                let shown = versions.first { $0.id == picked } ?? artifact
                ArtifactInline(artifact: shown, versions: versions, picked: $picked, fleet: fleet, key: key,
                               open: { open(shown.id) })
                    .id(shown.id)
            }
        }
        #if os(iOS)
        .fullScreenCover(isPresented: Binding { viewing != nil } set: { if !$0 { viewing = nil } }) {
            ArtifactViewer(fleet: fleet, key: key, start: viewing ?? artifact.id)
        }
        #endif
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("artifact")
    }

    private func open(_ id: UInt64) {
        #if os(macOS)
        openWindow(value: ArtifactViewer.Ref(key: key, id: id))
        #else
        viewing = id
        #endif
    }
}

/// An earlier publish of an artifact published again: one quiet line where it was, naming its
/// version and that a newer one follows. A click opens it in the viewer.
private struct ArtifactEarlier: View {
    let artifact: Artifact
    /// Its version's number, from 1.
    let number: Int
    let open: () -> Void

    var body: some View {
        Button(action: open) {
            HStack(alignment: .firstTextBaseline, spacing: Space.p6) {
                Image(systemName: artifact.symbol).foregroundStyle(Theme.tertiary)
                // The title gives way first: which version, and that a newer one follows, stay.
                Text(artifact.title).foregroundStyle(Theme.secondary).lineLimit(1)
                Text("· Version \(number), updated below").foregroundStyle(Theme.tertiary).lineLimit(1)
                    .layoutPriority(1)
            }
            .font(Theme.meta)
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .help("Open version \(number) of \(artifact.title)")
        .accessibilityIdentifier("artifact-earlier")
    }
}

/// How large an inline picture shows: at its natural size, never wider than its column nor
/// taller than `maxHeight`. A very tall one (more than `tallest` times as tall as wide) keeps
/// a readable width and shows its top, cropped at `maxHeight`.
struct PictureLayout: Layout {
    static let maxHeight: CGFloat = 480
    static let tallest: CGFloat = 2.5

    let natural: CGSize

    static func size(natural: CGSize, width: CGFloat) -> CGSize {
        guard natural.width > 0, natural.height > 0 else { return .zero }
        let fit = min(width, natural.width)
        let aspect = natural.height / natural.width
        if fit * aspect <= maxHeight { return CGSize(width: fit, height: fit * aspect) }
        return CGSize(width: min(fit, max(maxHeight / aspect, maxHeight / tallest)), height: maxHeight)
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        Self.size(natural: natural, width: proposal.width ?? natural.width)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        for subview in subviews { subview.place(at: bounds.origin, proposal: ProposedViewSize(bounds.size)) }
    }
}

/// What the thread shows of an artifact, then its caption.
private struct ArtifactInline: View {
    let artifact: Artifact
    let versions: [Artifact]
    @Binding var picked: UInt64?
    let fleet: Fleet
    let key: SessionKey
    let open: () -> Void
    /// The page's height as measured: kept by the transcript, so a page drawn again has it at
    /// once; its own, where nothing keeps it.
    @Environment(\.pageHeights) private var heights
    @State private var measured: CGFloat?
    /// The preview's width, once it is laid out.
    @State private var width: CGFloat?
    /// A picture or a PDF's first page, decoded once, with its size in points.
    @State private var picture: (image: SwiftUI.Image, size: CGSize)?
    /// The picture or PDF could not be read: it shows as a file, its caption alone.
    @State private var unreadable = false
    /// A recording's frame size, once read.
    @State private var videoSize: CGSize?
    @Environment(\.openURL) private var openURL
    #if os(iOS)
    /// The file Download shares.
    @State private var file: URL?
    #endif

    private var data: Data? { fleet.attachments[artifact.attachment.attachmentId] }

    /// Shown as a file, the caption alone: one the thread can't show, or a picture or PDF that
    /// could not be read.
    private var asFile: Bool { artifact.kind == .file || unreadable }

    var body: some View {
        VStack(alignment: .leading, spacing: Space.p4) {
            if !asFile { preview }
            caption
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .task {
            await fleet.fetchAttachment(artifact.attachment.attachmentId, of: key)
            if artifact.rendered { await fleet.fetchPreview(artifact.attachment.attachmentId, of: key) }
        }
        // Once its bytes are here; the block is drawn anew for another version.
        .task(id: data != nil) {
            guard let data else { return }
            switch artifact.kind {
            case .image, .pdf:
                picture = artifact.kind == .image ? Self.picture(data) : Self.firstPage(data)
                unreadable = picture == nil
            case .video:
                if let file = try? artifact.file(data) { videoSize = await Artifact.videoSize(file) }
            default: break
            }
        }
    }

    @ViewBuilder private var preview: some View {
        if let data, let page = artifact.page(in: fleet) {
            switch artifact.kind {
            case .image, .pdf:
                if let picture {
                    PictureLayout(natural: picture.size) {
                        // Exactly the frame the layout gives it; a cropped one shows its top.
                        Color.clear
                            .overlay(alignment: .top) {
                                picture.image.resizable().interpolation(.high).scaledToFill()
                            }
                            .hairline()
                    }
                    .opening(open)
                    .accessibilityLabel(artifact.title)
                } else {
                    placeholder
                }
            case .video:
                // 16:9 until its own frame size is read.
                PictureLayout(natural: videoSize ?? CGSize(width: 1920, height: 1080)) {
                    ArtifactVideo(artifact: artifact, data: data).hairline()
                }
            case .page:
                pagePreview(page)
            case .text:
                Text(CodeHighlight.attributed(String(decoding: data.prefix(4 * 1024), as: UTF8.self),
                                              language: artifact.language))
                    .font(Theme.monoSmall)
                    .foregroundStyle(Theme.text)
                    .lineLimit(14)
                    .frame(maxWidth: .infinity, alignment: .topLeading)
                    .padding(Space.p12)
                    .background(Theme.raised)
                    .hairline()
                    .opening(open)
            case .file:
                EmptyView()
            }
        } else {
            placeholder
        }
    }

    /// Where the thing will be, while it is fetched.
    private var placeholder: some View {
        Theme.raised
            .frame(height: 160)
            .overlay { ProgressView().controlSize(.small).tint(Theme.tertiary) }
            .hairline()
    }

    /// The page's first screen, fitted to the column: a picture of the page, not a page to use,
    /// so swipes scroll the thread and a click opens it. A short page shows whole; a longer one
    /// its top, as tall as a 4:3 screen of the column's width, and never above the pictures' cap.
    private func pagePreview(_ page: Data) -> some View {
        let id = artifact.attachment.attachmentId
        return PageLayout.Preview(height: measured ?? heights?.heights[id]) {
            // Drawn again at the width it showed at, it is the picture it was, from its first
            // layout, before it knows its width: a web view made for that one layout took the
            // stall the picture saves, and could stay on a busy main thread.
            if let picture = heights?.pictures[id], abs(picture.width - (width ?? picture.width)) < 0.5 {
                Image(decorative: picture.image, scale: CGFloat(picture.image.width) / max(picture.width, 1))
                    .resizable()
                    .frame(maxWidth: .infinity, alignment: .top)
                    .accessibilityIdentifier("artifact-picture")
            } else {
                SandboxedWebView(html: String(decoding: page, as: UTF8.self), thumbnail: true,
                                 measured: { height in
                                     measured = height
                                     heights?.heights[id] = height
                                 }, pictured: { page in
                                     heights?.pictures[id] = page.kept(for: width)
                                 })
            }
        }
        .clipped()
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
        .allowsHitTesting(false)
        .hairline()
        .opening(open)
    }

    /// The title and what it is, the version menu when it has versions, then Open and ⋯: on one
    /// line where it fits, else the title over the rest.
    private var caption: some View {
        TimelineView(.periodic(from: .now, by: 60)) { context in
            let link = artifact.link(at: context.date)
            let actions = artifact.actions(at: context.date, opensFiles: ArtifactBrowser.opensFiles)
            HStack(alignment: .center, spacing: Space.p4) {
                if asFile {
                    Image(systemName: artifact.symbol).font(Theme.body).foregroundStyle(Theme.tertiary)
                }
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: Space.p4) {
                        Text("\(title) · \(meta(link: link))").lineLimit(1)
                        versionMenu
                    }
                    VStack(alignment: .leading, spacing: 0) {
                        title.lineLimit(2)
                        HStack(spacing: Space.p4) {
                            Text(meta(link: link)).lineLimit(1)
                            versionMenu
                        }
                    }
                }
                .font(Theme.meta)
                .foregroundStyle(Theme.tertiary)
                .layoutPriority(1)
                Spacer(minLength: Space.p8)
                Button("Open", action: open)
                    .buttonStyle(.ghost).controlSize(.small)
                    .fixedSize()
                    .disabled(data == nil)
                    .help("Open in the viewer")
                    .accessibilityIdentifier("artifact-open")
                MoreMenu(help: "More for \(artifact.title)") {
                    ForEach(actions.filter { $0 != .open }, id: \.self) { item($0, link: link) }
                    if let link {
                        ShareLink(item: link, subject: Text(artifact.title)) { Label("Share…", systemImage: "square.and.arrow.up") }
                    }
                }
                .controlSize(.small)
                .fixedSize()
                .accessibilityIdentifier("artifact-more")
            }
            .contextMenu {
                if let link {
                    Button("Copy link", systemImage: "link") { Clipboard.string = link.absoluteString }
                    ShareLink(item: link, subject: Text(artifact.title))
                }
            }
        }
        #if os(iOS)
        .task(id: data != nil) { file = data.flatMap { try? artifact.file($0) } }
        #endif
    }

    private var title: Text {
        Text(artifact.title).foregroundStyle(asFile ? Theme.text : Theme.secondary)
    }

    /// "Version 3 of 3", a menu of every version, newest first; picking one shows it here.
    @ViewBuilder private var versionMenu: some View {
        if versions.count > 1, let number = versions.firstIndex(of: artifact).map({ $0 + 1 }) {
            Menu {
                Picker("Version", selection: Binding { artifact.id } set: { picked = $0 }) {
                    ForEach(Array(versions.enumerated()).reversed(), id: \.element.id) { index, version in
                        Text(index == versions.count - 1 ? "Version \(index + 1), newest" : "Version \(index + 1)")
                            .tag(version.id)
                    }
                }
                .pickerStyle(.inline)
            } label: {
                HStack(spacing: Space.p2) {
                    Text("· Version \(number) of \(versions.count)")
                    Image(systemName: "chevron.up.chevron.down").imageScale(.small)
                }
                .font(Theme.meta)
                .foregroundStyle(Theme.tertiary)
                .contentShape(.rect)
            }
            .menuStyle(.button)
            .buttonStyle(.plain)
            .menuIndicator(.hidden)
            .fixedSize()
            .help("Show another version")
            .accessibilityLabel("Version \(number) of \(versions.count)")
            .accessibilityIdentifier("artifact-versions")
        }
    }

    /// `action` as an item of the ⋯ menu.
    @ViewBuilder private func item(_ action: Artifact.Action, link: URL?) -> some View {
        #if os(iOS)
        // iOS saves through the share sheet: Save to Files, Save Image.
        if action == .download, let file {
            ShareLink(item: file) { Label("Download", systemImage: "square.and.arrow.down") }
        } else if action != .download {
            Button(title(action), systemImage: symbol(action)) { perform(action, link: link) }
        }
        #else
        Button(title(action), systemImage: symbol(action)) { perform(action, link: link) }
            .disabled((action == .download && data == nil)
                || (action == .browser && link == nil && artifact.page(in: fleet) == nil))
        #endif
    }

    private func title(_ action: Artifact.Action) -> String {
        switch action {
        case .open: "Open"
        case .download: "Download"
        case .copyLink: "Copy link"
        case .browser: "Open in browser"
        }
    }

    private func symbol(_ action: Artifact.Action) -> String {
        switch action {
        case .open: "arrow.up.left.and.arrow.down.right"
        case .download: "square.and.arrow.down"
        case .copyLink: "link"
        case .browser: "safari"
        }
    }

    private func perform(_ action: Artifact.Action, link: URL?) {
        switch action {
        case .open: open()
        case .download: download()
        case .copyLink:
            Clipboard.string = link?.absoluteString
            fleet.toast = Toast(text: "Link copied")
        case .browser:
            if let link {
                openURL(link)
            } else if let page = artifact.page(in: fleet) {
                ArtifactBrowser.open(artifact, page: page, fleet: fleet)
            }
        }
    }

    /// Saves the file to the Mac's Downloads, saying so with Show in Finder.
    private func download() {
        #if os(macOS)
        guard let data else { return }
        do {
            let folder = try FileManager.default.url(for: .downloadsDirectory, in: .userDomainMask,
                                                     appropriateFor: nil, create: false)
            let file = artifact.download(in: folder)
            try data.write(to: file, options: .withoutOverwriting)
            fleet.toast = Toast(text: "Saved to Downloads", reveal: file)
        } catch {
            fleet.toast = .failure("Could not save \(artifact.name)", error)
        }
        #endif
    }

    private func meta(link: URL?) -> String {
        let reach = link != nil ? "Public link" : artifact.url == nil ? "No public link" : "Link expired"
        return "\(artifact.summary) · \(reach)"
    }

    /// The picture in `data`, with its size in points (`Artifact.pictureSize`).
    private static func picture(_ data: Data) -> (SwiftUI.Image, CGSize)? {
        guard let size = Artifact.pictureSize(data) else { return nil }
        #if os(macOS)
        guard let image = NSImage(data: data) else { return nil }
        return (SwiftUI.Image(nsImage: image), size)
        #else
        guard let image = UIImage(data: data) else { return nil }
        return (SwiftUI.Image(uiImage: image), size)
        #endif
    }

    /// A PDF's first page as a picture, at its own size in points, drawn sharp at twice that.
    private static func firstPage(_ data: Data) -> (SwiftUI.Image, CGSize)? {
        guard let page = PDFDocument(data: data)?.page(at: 0) else { return nil }
        let size = page.bounds(for: .mediaBox).size
        let sharp = CGSize(width: size.width * 2, height: size.height * 2)
        #if os(macOS)
        return (SwiftUI.Image(nsImage: page.thumbnail(of: sharp, for: .mediaBox)), size)
        #else
        return (SwiftUI.Image(uiImage: page.thumbnail(of: sharp, for: .mediaBox)), size)
        #endif
    }
}

private extension View {
    /// Opens the viewer on a click anywhere on it.
    func opening(_ open: @escaping () -> Void) -> some View {
        contentShape(.rect).onTapGesture(perform: open).accessibilityAddTraits(.isButton)
    }

    /// Rounds an inline preview's corners and draws its hairline: no card around it.
    func hairline() -> some View {
        clipShape(.rect(cornerRadius: Radius.md))
            .overlay { RoundedRectangle(cornerRadius: Radius.md).strokeBorder(Theme.stroke, lineWidth: 1) }
    }
}

/// Opens a private artifact, which has no link, in the browser: the Mac opens a copy of its
/// `page` (`Artifact.page(in:)`) with the default browser, never with the app its type opens in,
/// which for a `.tsx` or `.md` is an editor. iOS opens no local files.
enum ArtifactBrowser {
    #if os(macOS)
    static let opensFiles = true
    #else
    static let opensFiles = false
    #endif

    @MainActor static func open(_ artifact: Artifact, page: Data, fleet: Fleet) {
        #if os(macOS)
        do {
            let file = try artifact.browserFile(page)
            // The app that opens web links is the default browser.
            guard let web = URL(string: "https://herder.sh"),
                  let browser = NSWorkspace.shared.urlForApplication(toOpen: web) else {
                NSWorkspace.shared.open(file)
                return
            }
            NSWorkspace.shared.open([file], withApplicationAt: browser, configuration: NSWorkspace.OpenConfiguration())
        } catch {
            fleet.toast = .failure("Could not open \(artifact.name)", error)
        }
        #endif
    }
}

/// A recording, played from a file of its own: AVPlayer plays files, not bytes.
struct ArtifactVideo: View {
    let artifact: Artifact
    let data: Data
    @State private var player: AVPlayer?

    var body: some View {
        Group {
            if let player { VideoPlayer(player: player) } else { Theme.raised }
        }
        .task(id: artifact.attachment.attachmentId) { player = (try? artifact.file(data)).map(AVPlayer.init(url:)) }
    }
}
