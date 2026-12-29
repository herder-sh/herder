#if canImport(SwiftUI)
import SwiftUI

/// The Live Activity's colours: herder's own, as its theme has them on dark, which a Live
/// Activity always is here. The extension that draws it does not link HerderKit.
enum ActivityPalette {
    /// `Theme.attention`: what the person should look at.
    static let attention = Color(red: 1, green: 159 / 255, blue: 10 / 255)
    /// `Theme.failure`'s red, which the system's own recorder has too: herder records.
    static let recording = Color(red: 1, green: 69 / 255, blue: 58 / 255)
}
#endif
