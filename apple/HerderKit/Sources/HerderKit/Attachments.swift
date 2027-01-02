import Herder
import ImageIO
import SwiftUI
import UniformTypeIdentifiers
#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// Images for a prompt: in a type and size the daemon takes (`imageMediaTypes()`,
/// `maxImageBytes()`, `maxPromptAttachmentBytes()`), and no larger than `longEdge` pixels on
/// their long edge. Others are
/// scaled down first, as JPEG, or as PNG if they were one and still fit, so a screenshot's text
/// stays sharp. No provider looks at more pixels, so the upload is smaller and nothing is lost.
enum ImageAttachment {
    struct Refused: LocalizedError {
        let errorDescription: String?
    }

    /// The longest edge, in pixels, an image is sent at; the TUI's too.
    static let longEdge = 2048

    /// An image from its bytes, as the photo library, the clipboard, a drop or a file gives them.
    /// Its type is the one its bytes are in, whatever their source says.
    static func make(_ data: Data) throws -> Herder.Image {
        let limit = Int(maxImageBytes())
        let refused = Refused(errorDescription: "That image cannot be sent: it is not a picture, or it is too large.")
        guard let source = CGImageSourceCreateWithData(data as CFData, nil), CGImageSourceGetCount(source) > 0 else {
            throw refused
        }
        let type = CGImageSourceGetType(source).flatMap { UTType($0 as String) }
        let mediaType = type?.preferredMIMEType
        let taken = mediaType.map { imageMediaTypes().contains($0) } ?? false
        let edge = longestEdge(source)
        // A GIF goes as it is, which keeps its animation.
        if let mediaType, taken, data.count <= limit, edge <= longEdge || type?.conforms(to: .gif) == true {
            return Herder.Image(mediaType: mediaType, data: data)
        }
        guard let scaled = scaled(source, from: edge, limit: limit, png: taken && type?.conforms(to: .png) == true) else {
            throw refused
        }
        return scaled
    }

    /// The image's long edge in pixels; 0 when its properties do not say.
    private static func longestEdge(_ source: CGImageSource) -> Int {
        let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any]
        let width = properties?[kCGImagePropertyPixelWidth] as? Int ?? 0
        let height = properties?[kCGImagePropertyPixelHeight] as? Int ?? 0
        return max(width, height)
    }

    /// Of `added`, those that fit in a prompt already carrying `carried` bytes of images and
    /// files, in order, and why the rest do not. A PNG that does not fit goes as a JPEG of the
    /// same size in pixels when that does: a screenshot's is several times smaller.
    static func fitting(_ added: [Herder.Image], carried: Int) -> (images: [Herder.Image], refused: String?) {
        let limit = Int(maxPromptAttachmentBytes())
        var total = carried
        var kept: [Herder.Image] = []
        var refused: String?
        for var image in added {
            if total < limit, total + image.data.count > limit, let smaller = jpeg(image, limit: limit - total) {
                image = smaller
            }
            guard total + image.data.count <= limit else {
                refused = "That image would take the prompt over \(FileAttachment.size(Int64(limit))) of attachments."
                continue
            }
            total += image.data.count
            kept.append(image)
        }
        return (kept, refused)
    }

    /// A PNG as a JPEG of the same size in pixels, if that is within `limit` bytes.
    private static func jpeg(_ image: Herder.Image, limit: Int) -> Herder.Image? {
        guard image.mediaType == "image/png", let source = CGImageSourceCreateWithData(image.data as CFData, nil) else {
            return nil
        }
        return scaled(source, from: longestEdge(source), limit: limit, png: false, halving: false)
    }

    /// The image within `longEdge` and `limit` bytes, upright, halving it until it fits unless
    /// `halving` is off.
    private static func scaled(_ source: CGImageSource, from edge: Int, limit: Int, png: Bool,
                               halving: Bool = true) -> Herder.Image? {
        var size = edge > 0 ? min(edge, longEdge) : longEdge
        repeat {
            let options: [CFString: Any] = [
                kCGImageSourceCreateThumbnailFromImageAlways: true,
                kCGImageSourceCreateThumbnailWithTransform: true,
                kCGImageSourceThumbnailMaxPixelSize: size,
            ]
            guard let image = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary) else { return nil }
            if png, let out = encode(image, as: .png), out.count <= limit {
                return Herder.Image(mediaType: "image/png", data: out)
            }
            if let out = encode(image, as: .jpeg), out.count <= limit {
                return Herder.Image(mediaType: "image/jpeg", data: out)
            }
            size /= 2
        } while halving && size >= 64
        return nil
    }

    private static func encode(_ image: CGImage, as type: UTType) -> Data? {
        let out = NSMutableData()
        guard let destination = CGImageDestinationCreateWithData(out, type.identifier as CFString, 1, nil) else {
            return nil
        }
        CGImageDestinationAddImage(destination, image, [kCGImageDestinationLossyCompressionQuality: 0.85] as CFDictionary)
        return CGImageDestinationFinalize(destination) ? out as Data : nil
    }

    #if os(macOS)
    /// Whether a pasteboard holds an image, by its types alone, without reading it.
    static func available(_ board: NSPasteboard = .general) -> Bool {
        board.availableType(from: [.png, .tiff, NSPasteboard.PasteboardType(UTType.jpeg.identifier),
                                   NSPasteboard.PasteboardType(UTType.gif.identifier),
                                   NSPasteboard.PasteboardType(UTType.webP.identifier)]) != nil
            || board.canReadObject(forClasses: [NSURL.self], options: [.urlReadingContentsConformToTypes: [UTType.image.identifier]])
    }

    /// A pasteboard's images, when it holds any: the clipboard's, or a drag's.
    static func from(_ board: NSPasteboard = .general) -> [Herder.Image] {
        if let urls = board.readObjects(forClasses: [NSURL.self], options: [.urlReadingContentsConformToTypes: [UTType.image.identifier]]) as? [URL],
           !urls.isEmpty {
            return urls.compactMap { url in
                (try? Data(contentsOf: url)).flatMap { try? make($0) }
            }
        }
        for type in [UTType.png, .jpeg, .tiff, .gif, .webP] {
            if let data = board.data(forType: NSPasteboard.PasteboardType(type.identifier)) {
                return (try? make(data)).map { [$0] } ?? []
            }
        }
        return []
    }
    #else
    /// The clipboard's images, when it holds any. Items copied as bytes come as they are;
    /// those copied as pictures, as PNG.
    static func from(_ board: UIPasteboard) -> [Herder.Image] {
        let images = images(in: board.items)
        if !images.isEmpty { return images }
        return (board.images ?? []).compactMap { picture in
            picture.pngData().flatMap { try? make($0) }
        }
    }
    #endif

    /// The images among pasteboard items, one per item that holds an image's bytes: in a type
    /// the daemon takes if the item has one, else in another to be converted.
    static func images(in items: [[String: Any]]) -> [Herder.Image] {
        let accepted = Set(imageMediaTypes())
        func taken(_ type: UTType) -> Bool { type.preferredMIMEType.map { accepted.contains($0) } ?? false }
        return items.compactMap { item in
            let candidates = item.compactMap { entry -> (type: UTType, data: Data)? in
                guard let type = UTType(entry.key), type.conforms(to: .image), let data = entry.value as? Data
                else { return nil }
                return (type, data)
            }
            .sorted { a, b in
                taken(a.type) != taken(b.type) ? taken(a.type) : a.type.identifier < b.type.identifier
            }
            for candidate in candidates {
                if let image = try? make(candidate.data) { return image }
            }
            return nil
        }
    }

    /// Loads dropped items' images.
    @MainActor static func load(_ providers: [NSItemProvider]) async -> [Herder.Image] {
        var images: [Herder.Image] = []
        for provider in providers where provider.hasItemConformingToTypeIdentifier(UTType.image.identifier) {
            let type = provider.registeredTypeIdentifiers.compactMap(UTType.init).first { $0.conforms(to: .image) }
            if let data = try? await provider.loadData(type: type ?? .image), let image = try? make(data) {
                images.append(image)
            }
        }
        return images
    }
}

/// Files of any type for a prompt, which the agent reads on the session's machine under their
/// own names, within the daemon's limits (`maxFileBytes()`, `maxFileNameBytes()`,
/// `maxPromptAttachmentBytes()`).
enum FileAttachment {
    /// A file from where it is on this device: picked, imported or dropped.
    static func make(_ url: URL) throws -> PromptFile {
        let name = name(url.lastPathComponent)
        guard let data = try? Data(contentsOf: url) else {
            throw ImageAttachment.Refused(errorDescription: "\(name) cannot be read.")
        }
        return try make(name: name, data: data)
    }

    /// A file from its name and bytes.
    static func make(name: String, data: Data) throws -> PromptFile {
        let limit = Int64(maxFileBytes())
        guard data.count <= limit else {
            throw ImageAttachment.Refused(errorDescription: tooLarge(name, bytes: Int64(data.count), limit: limit))
        }
        return PromptFile(name: self.name(name), data: data)
    }

    /// Files and images picked or dropped together: a picture as an image the agent sees,
    /// anything else, or a picture that cannot go as an image, as a file. Says why one could not
    /// be taken.
    static func sort(_ urls: [URL]) -> (images: [Herder.Image], files: [PromptFile], refused: String?) {
        var images: [Herder.Image] = []
        var files: [PromptFile] = []
        var refused: String?
        for url in urls {
            let type = UTType(filenameExtension: url.pathExtension)
            if type?.conforms(to: .image) == true, let data = try? Data(contentsOf: url),
               let image = try? ImageAttachment.make(data) {
                images.append(image)
                continue
            }
            do { files.append(try make(url)) } catch { refused = error.localizedDescription }
        }
        return (images, files, refused)
    }

    /// Of `added`, those that fit in a prompt already carrying `carried` bytes of images and
    /// files, in order, and why the rest do not.
    static func fitting(_ added: [PromptFile], carried: Int) -> (files: [PromptFile], refused: String?) {
        let limit = Int(maxPromptAttachmentBytes())
        var total = carried
        var kept: [PromptFile] = []
        var refused: String?
        for file in added {
            guard total + file.data.count <= limit else {
                refused = "\(file.name) would take the prompt over \(size(Int64(limit))) of attachments."
                continue
            }
            total += file.data.count
            kept.append(file)
        }
        return (kept, refused)
    }

    /// `raw` as the daemon takes a file's name: no folders, no control characters, within its
    /// byte limit, keeping the extension when it is cut.
    static func name(_ raw: String) -> String {
        var name = String(raw.map { character -> Character in
            let control = character.unicodeScalars.contains { $0.properties.generalCategory == .control }
            return character == "/" || character == "\\" || control ? "_" : character
        })
        let limit = Int(maxFileNameBytes())
        if name.utf8.count > limit {
            let ext = (name as NSString).pathExtension
            var stem = (name as NSString).deletingPathExtension
            let suffix = ext.isEmpty || ext.utf8.count >= limit / 2 ? "" : "." + ext
            while !stem.isEmpty && stem.utf8.count + suffix.utf8.count > limit { stem.removeLast() }
            name = stem + suffix
        }
        return name.isEmpty || name == "." || name == ".." ? "file" : name
    }

    /// Why a file is not taken, calmly and once: "raw.png is 7.4 MB; files can be up to 5 MB."
    static func tooLarge(_ name: String, bytes: Int64, limit: Int64) -> String {
        "\(name) is \(size(bytes)); files can be up to \(size(limit))."
    }

    static func size(_ bytes: Int64) -> String { ByteCountFormatter.string(fromByteCount: bytes, countStyle: .file) }

    /// The symbol that stands for a file of this name's type.
    static func symbol(_ name: String) -> String {
        guard let type = UTType(filenameExtension: (name as NSString).pathExtension) else { return "doc" }
        if type.conforms(to: .pdf) { return "doc.richtext" }
        if type.conforms(to: .spreadsheet) || type.conforms(to: .commaSeparatedText) { return "tablecells" }
        if type.conforms(to: .archive) { return "doc.zipper" }
        if type.conforms(to: .image) { return "photo" }
        if type.conforms(to: .sourceCode) { return "chevron.left.forwardslash.chevron.right" }
        if type.conforms(to: .text) { return "doc.text" }
        return "doc"
    }

    /// Loads dropped items' files: each one that is a file on this device, by its URL.
    @MainActor static func urls(_ providers: [NSItemProvider]) async -> [URL] {
        var urls: [URL] = []
        for provider in providers where provider.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier) {
            if let url = try? await provider.loadFileURL() { urls.append(url) }
        }
        return urls
    }
}

/// A file going with a prompt, or sent with one: its type's symbol, name and size.
struct FileChip: View {
    let name: String
    let size: Int64
    /// Takes it off the prompt; absent once it is sent.
    var remove: (() -> Void)?

    var body: some View {
        HStack(spacing: Space.p6) {
            SwiftUI.Image(systemName: FileAttachment.symbol(name)).foregroundStyle(Theme.secondary)
            Text(name).lineLimit(1).truncationMode(.middle).foregroundStyle(Theme.text)
            Text(FileAttachment.size(size)).foregroundStyle(Theme.tertiary).monospacedDigit().fixedSize()
            if let remove {
                Button(action: remove) {
                    SwiftUI.Image(systemName: "xmark.circle.fill").foregroundStyle(Theme.tertiary).hitOutset()
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Remove \(name)")
            }
        }
        .font(Theme.meta)
        .padding(.horizontal, Space.p8)
        .frame(maxWidth: 260, minHeight: ControlHeight.sm)
        .surface(radius: Radius.sm, fill: Theme.raised)
        .accessibilityElement(children: .combine)
    }
}

/// The files about to go with a prompt, each removable.
struct FileStrip: View {
    let files: [PromptFile]
    let remove: (Int) -> Void

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: Space.p8) {
                ForEach(Array(files.enumerated()), id: \.offset) { index, file in
                    FileChip(name: file.name, size: Int64(file.data.count)) { remove(index) }
                }
            }
            .padding(.horizontal, Space.p16)
            .padding(.top, Space.p12)
        }
        .accessibilityIdentifier("file-strip")
    }
}

/// The files a user message carried, as chips; the agent read them on the machine.
struct MessageFiles: View {
    /// Name and size of each.
    let files: [(name: String, size: Int64)]

    var body: some View {
        FlowLayout(spacing: 6, lineSpacing: 6) {
            ForEach(Array(files.enumerated()), id: \.offset) { _, file in
                FileChip(name: file.name, size: file.size)
            }
        }
    }
}

extension NSItemProvider {
    /// The URL of a dropped file.
    @MainActor func loadFileURL() async throws -> URL {
        try await withCheckedThrowingContinuation { continuation in
            _ = loadObject(ofClass: URL.self) { @Sendable url, error in
                if let url { continuation.resume(returning: url) } else {
                    continuation.resume(throwing: error ?? CocoaError(.fileReadUnknown))
                }
            }
        }
    }

    @MainActor func loadData(type: UTType) async throws -> Data {
        try await withCheckedThrowingContinuation { continuation in
            // The provider answers on a queue of its own, not the main actor's.
            _ = loadDataRepresentation(for: type) { @Sendable data, error in
                if let data { continuation.resume(returning: data) } else {
                    continuation.resume(throwing: error ?? CocoaError(.fileReadUnknown))
                }
            }
        }
    }
}

/// Image bytes shown as a picture, with a fixed height.
struct Picture: View {
    let data: Data
    var height: CGFloat = 120

    var body: some View {
        #if os(macOS)
        if let image = NSImage(data: data) {
            SwiftUI.Image(nsImage: image).resizable().scaledToFit().frame(height: height)
                .clipShape(.rect(cornerRadius: Radius.md))
        }
        #else
        if let image = UIImage(data: data) {
            SwiftUI.Image(uiImage: image).resizable().scaledToFit().frame(height: height)
                .clipShape(.rect(cornerRadius: Radius.md))
        }
        #endif
    }
}

/// The images about to go with a prompt, each removable.
struct AttachmentStrip: View {
    let images: [Herder.Image]
    /// Smaller, and with no margin of its own: among other things rather than atop a composer.
    var inline = false
    let remove: (Int) -> Void

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: Space.p8) {
                ForEach(Array(images.enumerated()), id: \.offset) { index, image in
                    Picture(data: image.data, height: inline ? 44 : 64)
                        .overlay(alignment: .topTrailing) {
                            Button { remove(index) } label: {
                                SwiftUI.Image(systemName: "xmark.circle.fill")
                                    .foregroundStyle(Theme.text, .ground)
                                    .hitOutset()
                            }
                            .buttonStyle(.plain)
                            .accessibilityLabel("Remove image \(index + 1)")
                            .padding(Space.p4)
                        }
                }
            }
            .padding(.horizontal, inline ? 0 : Space.p16)
            .padding(.top, inline ? 0 : Space.p12)
        }
        .accessibilityIdentifier("attachment-strip")
    }
}

/// A user message's images, fetched from the machine once.
// screen: message-images
struct MessageImages: View {
    let fleet: Fleet
    let key: SessionKey
    /// The message's images, not its files.
    let attachments: [Attachment]

    var body: some View {
        HStack(spacing: Space.p8) {
            ForEach(attachments, id: \.attachmentId) { attachment in
                Group {
                    if let data = fleet.attachments[attachment.attachmentId] {
                        Picture(data: data, height: 140)
                    } else {
                        RoundedRectangle(cornerRadius: Radius.md).fill(Theme.raised)
                            .frame(width: 140, height: 100)
                            .overlay { ProgressView().controlSize(.small).tint(Theme.tertiary) }
                    }
                }
                .task { await fleet.fetchAttachment(attachment.attachmentId, of: key) }
            }
        }
    }
}

extension Attachment {
    /// Whether it is a file the agent read on the machine, rather than an image it saw.
    var isFile: Bool { name != nil }
}

#if os(iOS)
/// The camera, to take a photo for a prompt: `taken` gets it as JPEG, or nil if cancelled.
/// SwiftUI has no camera picker of its own.
struct CameraPicker: UIViewControllerRepresentable {
    let taken: (Data?) -> Void

    static var available: Bool { UIImagePickerController.isSourceTypeAvailable(.camera) }

    func makeCoordinator() -> Coordinator { Coordinator(taken: taken) }

    func makeUIViewController(context: Context) -> UIImagePickerController {
        let picker = UIImagePickerController()
        picker.sourceType = .camera
        picker.delegate = context.coordinator
        return picker
    }

    func updateUIViewController(_ picker: UIImagePickerController, context: Context) {}

    @MainActor final class Coordinator: NSObject, UIImagePickerControllerDelegate, UINavigationControllerDelegate {
        let taken: (Data?) -> Void

        init(taken: @escaping (Data?) -> Void) { self.taken = taken }

        func imagePickerController(_ picker: UIImagePickerController,
                                   didFinishPickingMediaWithInfo info: [UIImagePickerController.InfoKey: Any]) {
            // `ImageAttachment.make` scales it down and turns it upright from its orientation.
            taken((info[.originalImage] as? UIImage)?.jpegData(compressionQuality: 0.9))
        }

        func imagePickerControllerDidCancel(_ picker: UIImagePickerController) { taken(nil) }
    }
}
#endif
