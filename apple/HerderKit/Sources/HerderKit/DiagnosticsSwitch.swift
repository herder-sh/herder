import Foundation
import Herder
import Observation
import SwiftUI

/// Whether this app shares diagnostics with herder's Sentry and PostHog: one switch, off until
/// the person turns it on. The app asks once, calmly, on first launch (`DiagnosticsAsk`); the
/// switch then stays on the You page. Turning it off stops everything at once: the client core
/// drops what it has not sent (`setDiagnostics(nil)`).
@MainActor @Observable
final class DiagnosticsSwitch {
    static let shared = DiagnosticsSwitch()

    static let onKey = "diagnosticsOn"
    static let askedKey = "diagnosticsAsked"
    static let installIdKey = "diagnosticsInstallId"

    /// Whether the app shares diagnostics.
    private(set) var on: Bool
    /// Whether the person has answered, on first launch or with the switch.
    private(set) var asked: Bool

    @ObservationIgnored private let defaults: UserDefaults
    @ObservationIgnored private let keys: (sentryDsn: String?, posthogToken: String?)
    @ObservationIgnored private let share: @MainActor (Diagnostics?) -> Void

    /// `keys` are the write-only client keys the build was made with; `share` hands the
    /// diagnostics in effect to the client core.
    init(defaults: UserDefaults = .standard,
         keys: (sentryDsn: String?, posthogToken: String?) = DiagnosticsSwitch.buildKeys,
         share: @escaping @MainActor (Diagnostics?) -> Void = DiagnosticsSwitch.shareEverywhere) {
        self.defaults = defaults
        self.keys = keys
        self.share = share
        on = defaults.bool(forKey: Self.onKey)
        asked = defaults.bool(forKey: Self.askedKey)
    }

    /// Hands `diagnostics` to the client core, for its traces, and to Sentry in the app.
    static func shareEverywhere(_ diagnostics: Diagnostics?) {
        setDiagnostics(diagnostics: diagnostics)
        AppSentry.apply(dsn: diagnostics?.sentryDsn, installId: diagnostics?.installId)
    }

    /// The name of `command`'s case in snake case, such as `send_prompt`: what its span
    /// records of it, never its contents.
    nonisolated static func name(of command: CommandBody) -> String {
        let label = Mirror(reflecting: command).children.first?.label ?? String(describing: command)
        var name = ""
        for character in label where character.isLetter || character.isNumber {
            if character.isUppercase, !name.isEmpty { name.append("_") }
            name.append(contentsOf: character.lowercased())
        }
        return name
    }

    /// Hands the switch, as saved, to the client core; at launch.
    func apply() {
        share(diagnostics)
    }

    /// Turns sharing on or off, and counts as the person's answer.
    func set(_ on: Bool) {
        self.on = on
        asked = true
        defaults.set(on, forKey: Self.onKey)
        defaults.set(true, forKey: Self.askedKey)
        apply()
    }

    /// Whether to ask on this launch: not yet answered, and neither a test's or a developer's
    /// profile (`HERDER_PROFILE`) nor a UI test's fake fleet (`HERDER_FAKE_FLEET`), whose
    /// screens must not change: the card would take the taps meant for the page under it.
    func shouldAsk(environment: [String: String] = ProcessInfo.processInfo.environment) -> Bool {
        !asked && environment["HERDER_PROFILE"] == nil && environment["HERDER_FAKE_FLEET"] == nil
    }

    /// What the client core shares with while the switch is on.
    var diagnostics: Diagnostics? {
        guard on else { return nil }
        return Diagnostics(installId: installId, sentryDsn: keys.sentryDsn, posthogToken: keys.posthogToken)
    }

    /// A random id for this install, made the first time it shares; it names nothing else.
    private var installId: String {
        if let id = defaults.string(forKey: Self.installIdKey), UUID(uuidString: id) != nil { return id }
        let id = UUID().uuidString.lowercased()
        defaults.set(id, forKey: Self.installIdKey)
        return id
    }

    /// The keys from the app's Info.plist, which the release build fills from its secrets;
    /// none in a build made without them, which then sends nothing anywhere.
    nonisolated static var buildKeys: (sentryDsn: String?, posthogToken: String?) {
        func key(_ name: String) -> String? {
            (Bundle.main.object(forInfoDictionaryKey: name) as? String).flatMap { $0.isEmpty ? nil : $0 }
        }
        return (key("HerderSentryDSN"), key("HerderPostHogToken"))
    }
}

/// The question on first launch: a card at the bottom of the window, which goes away once
/// answered. Nothing is sent before the person says yes.
// screen: diagnostics-ask
struct DiagnosticsAsk: View {
    let answer: (Bool) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: Space.p8) {
            Text("Help make herder faster?")
                .font(Theme.heading)
                .foregroundStyle(Theme.text)
            Text(ThisAppSection.explanation)
                .font(Theme.body)
                .foregroundStyle(Theme.secondary)
                .fixedSize(horizontal: false, vertical: true)
            HStack(spacing: Space.p8) {
                Spacer(minLength: 0)
                Button("Not Now") { answer(false) }
                    .buttonStyle(.secondary)
                    .accessibilityIdentifier("diagnostics-not-now")
                Button("Share Diagnostics") { answer(true) }
                    .buttonStyle(.primary)
                    .accessibilityIdentifier("diagnostics-share")
            }
            .padding(.top, Space.p8)
        }
        .padding(Space.p16)
        .frame(maxWidth: 480)
        .surface(radius: Radius.xl, fill: Theme.sheet)
        .floating()
        .padding(Space.p16)
    }
}

/// The You page's last group: what this app does on this device. Sharing diagnostics, updating
/// itself in the direct-download Mac app, and on iPad its keyboard shortcuts.
struct ThisAppSection: View {
    @Bindable var diagnostics: DiagnosticsSwitch

    static let explanation = "Share how long herder takes to connect, send and load, and its errors and crashes, "
        + "with herder’s developers. Never your prompts, transcripts, files, names or addresses. "
        + "Off until you turn it on; see herder.sh/privacy."

    var body: some View {
        SettingsList(title: "This app") {
            SwitchRow(title: "Share diagnostics", detail: "Timings, errors and crashes. Never your prompts or files.",
                      isOn: Binding(get: { diagnostics.on }, set: { diagnostics.set($0) }))
                .accessibilityIdentifier("diagnostics-switch")
                .help(Self.explanation)
            // The direct-download Mac app, which updates itself; it checks every day either way.
            if let update = AppUpdate.shared {
                RowDivider()
                SwitchRow(title: "Update automatically",
                          detail: "Downloads new versions of this app and installs them when it quits.",
                          isOn: Binding(get: { update.automaticallyDownloads },
                                        set: { update.setAutomaticallyDownloads($0) }))
                    .accessibilityIdentifier("app-update-switch")
            }
            #if os(iOS)
            if ShortcutsRow.shows {
                RowDivider()
                ShortcutsRow()
            }
            #endif
        }
    }
}
