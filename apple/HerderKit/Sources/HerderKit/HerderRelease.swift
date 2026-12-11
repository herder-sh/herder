import Foundation
import Observation

/// The newest herder release, which Hub › Updates names: the one a machine's Update installs.
/// Asked of herder's GitHub Releases at most once a day and kept between launches; until it
/// answers, or offline, the newest herder among your machines stands in.
@MainActor @Observable
final class HerderRelease {
    static let shared = HerderRelease()

    /// The newest release's version, as last asked.
    private(set) var latest: String?

    @ObservationIgnored private var asking = false
    /// When it was last asked, answered or not: one that failed is asked again an hour on.
    @ObservationIgnored private var tried: Date?
    @ObservationIgnored private let defaults = UserDefaults.standard
    private static let latestKey = "herderRelease.latest"
    private static let askedKey = "herderRelease.asked"
    /// `releases/latest` redirects to `releases/tag/v<version>`, as `herder update` reads it.
    private static let url = URL(string: "https://github.com/herder-sh/herder/releases/latest")

    private init() {
        latest = defaults.string(forKey: Self.latestKey)
    }

    /// The newest release known, asking again when the last answer is a day old.
    func newest() -> String? {
        askIfDue()
        return latest
    }

    private func askIfDue() {
        let asked = defaults.double(forKey: Self.askedKey)
        guard !asking, let url = Self.url, Date().timeIntervalSince1970 - asked >= 24 * 60 * 60,
              tried.map({ Date().timeIntervalSince($0) >= 60 * 60 }) ?? true
        else { return }
        asking = true
        tried = Date()
        Task {
            defer { asking = false }
            var request = URLRequest(url: url)
            request.httpMethod = "HEAD"
            guard let response = try? await URLSession.shared.data(for: request).1,
                  let version = response.url.flatMap(Self.version(fromTagURL:))
            else { return }
            defaults.set(version, forKey: Self.latestKey)
            defaults.set(Date().timeIntervalSince1970, forKey: Self.askedKey)
            if latest != version { latest = version }
        }
    }

    /// `0.29.1` from `…/releases/tag/v0.29.1`; nil for any other URL, as the release list
    /// GitHub redirects to when none is published.
    nonisolated static func version(fromTagURL url: URL) -> String? {
        let parts = url.pathComponents
        guard parts.count >= 2, parts[parts.count - 2] == "tag", let tag = parts.last else { return nil }
        let version = tag.hasPrefix("v") ? String(tag.dropFirst()) : tag
        guard !version.isEmpty, version.allSatisfy({ $0.isNumber || $0 == "." }) else { return nil }
        return version
    }
}
