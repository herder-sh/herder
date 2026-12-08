import SwiftUI

/// The watch's colours: watchOS's own, as its system apps use them: orange only for what waits
/// for you, blue for what works, the rest the system's text levels on black. Both the watch app
/// and the widget extension build this file.
enum Palette {
    static let needsYou = Color.orange
    static let running = Color.blue
    /// Text that says a session works.
    static let runningText = Color.blue
    static let text = Color.primary
    static let secondary = Color.secondary
    static let tertiary = Color.gray
    /// A row's line under its title.
    static let line = Color.secondary
    /// What you sent: the system's fill for a control on black.
    static let bubble = Color.gray.opacity(0.25)
}
