import Foundation

/// Tells when a person who talks has stopped, for a recording that nobody ends with a button:
/// from the microphone's level and the words written down so far, asked many times a second.
struct SpeechEnd {
    enum End: Equatable {
        /// The person has stopped, or never spoke.
        case stopped
        /// The longest such a recording may be, as in a noisy place or a pocket: what it heard is
        /// likely not meant for the agent.
        case tooLong
    }

    /// Quiet for this long after speech is the end of it.
    static let pause: TimeInterval = 2
    /// How long the person has to start, once herder hears the microphone: a speech model that
    /// still loads takes none of it.
    static let start: TimeInterval = 8
    static let longest: TimeInterval = 120
    /// A level below this is never speech, and the noise around never counts as more than `noisiest`.
    private static let quiet: Float = 0.03, noisiest: Float = 0.4

    private var began: TimeInterval?
    private var hearing: TimeInterval?
    private var heard: TimeInterval?
    private var words = ""
    /// The level of the place itself: at once as low as the lowest, and rising slowly.
    private var noise = SpeechEnd.noisiest

    /// Whether speech has ended at `now`, with the microphone at `level`, from 0 to 1, or `nil`
    /// while it is not known, and `words` written down so far.
    mutating func hears(_ level: Float?, words: String, at now: TimeInterval) -> End? {
        let began = began ?? now
        self.began = began
        if let level {
            if hearing == nil { hearing = now }
            // Exactly 0 is no sound measured, and tells nothing of the place.
            if level > 0 { noise = max(Self.quiet / 2, min(level, noise * 1.01, Self.noisiest)) }
            if level > max(Self.quiet, noise * 2) { heard = now }
        }
        if words != self.words {
            self.words = words
            heard = now
        }
        if now - began >= Self.longest { return .tooLong }
        if let heard { return now - heard >= Self.pause ? .stopped : nil }
        return hearing.map { now - $0 >= Self.start } == true ? .stopped : nil
    }
}
