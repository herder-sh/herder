import Foundation
import Observation

/// The app's own update, in the direct-download Mac app, which updates itself with Sparkle in
/// the app target: a newer herder for this Mac is a row in Hub › Updates, and This app has
/// Update automatically. nil in the App Store and TestFlight builds, which update elsewhere.
@MainActor @Observable
public final class AppUpdate {
    /// The app's updater, set once at launch by the build that has one.
    public static var shared: AppUpdate?

    /// A newer app, found by a scheduled check.
    public struct Found: Equatable, Sendable {
        public let version: String
        /// Downloaded already: a restart installs it.
        public let ready: Bool

        public init(version: String, ready: Bool) {
            self.version = version
            self.ready = ready
        }
    }

    /// The newer app found, until it is installed or put off.
    public var found: Found?
    /// Whether the app downloads and installs updates without asking.
    public private(set) var automaticallyDownloads: Bool

    @ObservationIgnored private let onUpdate: @MainActor () -> Void
    @ObservationIgnored private let onAutomaticallyDownloads: @MainActor (Bool) -> Void

    /// `update` brings the update found forward, or installs it once downloaded;
    /// `setAutomaticallyDownloads` saves the switch in the updater.
    public init(automaticallyDownloads: Bool, update: @escaping @MainActor () -> Void,
                setAutomaticallyDownloads: @escaping @MainActor (Bool) -> Void) {
        self.automaticallyDownloads = automaticallyDownloads
        onUpdate = update
        onAutomaticallyDownloads = setAutomaticallyDownloads
    }

    /// Hub › Updates' Update, or Restart to Update.
    func update() {
        onUpdate()
    }

    /// This app's Update automatically.
    func setAutomaticallyDownloads(_ on: Bool) {
        automaticallyDownloads = on
        onAutomaticallyDownloads(on)
    }
}
