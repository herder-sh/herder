import Foundation

/// A reply spoken on the watch, on its way to the iPhone to be turned into text: watchOS has no
/// speech recognition an app can use. It goes in pieces, one message each.
public enum WatchSpeech {
    /// The most audio one message carries: WatchConnectivity refuses a message much past 64 KB,
    /// and JSON carries the audio as base64, a third larger.
    public static let pieceSize = 40_000

    /// `audio` in pieces of at most `size` bytes, in order; one empty piece for no audio.
    public static func pieces(of audio: Data, size: Int = pieceSize) -> [Data] {
        guard !audio.isEmpty else { return [Data()] }
        return stride(from: audio.startIndex, to: audio.endIndex, by: size).map { start in
            audio[start..<min(start + size, audio.endIndex)]
        }
    }
}

/// The pieces of the spoken reply the iPhone is being sent, until it is whole. The watch records
/// one at a time: a piece of another recording drops what came of the one before.
public struct WatchSpeechPieces: Sendable {
    private var id: String?
    private var audio = Data()

    public init() {}

    /// Adds `piece` of recording `id`; the whole recording once its `last` piece is in.
    public mutating func add(_ piece: Data, of id: String, last: Bool) -> Data? {
        if id != self.id {
            self.id = id
            audio = Data()
        }
        audio.append(piece)
        guard last else { return nil }
        defer {
            self.id = nil
            audio = Data()
        }
        return audio
    }
}
