#if os(macOS)
import Foundation
import ServiceManagement
import SwiftUI

/// herder's daemon as a LaunchAgent of this app (P28.20): only the direct-download Mac app,
/// which is not sandboxed, bundles the `herder` binary (Contents/Helpers/herder) and the
/// agent's plist (Contents/Library/LaunchAgents), so "Run agents on this Mac" is one switch
/// there. The TestFlight build has neither and keeps This Mac's Terminal step.
@MainActor @Observable
final class ThisMacAgent {
    static let shared = ThisMacAgent()

    /// The plist's name, and the label `herder service install` gives the same daemon.
    nonisolated static let label = "sh.herder.daemon"

    /// Whether this build bundles the daemon: the direct-download build.
    nonisolated static let bundled = FileManager.default.fileExists(atPath: plist.path)
        && FileManager.default.isExecutableFile(atPath: binary.path)

    nonisolated static let binary = Bundle.main.bundleURL.appending(path: "Contents/Helpers/herder")
    nonisolated private static let plist = Bundle.main.bundleURL.appending(path: "Contents/Library/LaunchAgents/\(label).plist")
    /// Where `herder service install` puts the same daemon's agent.
    private static let cliPlist = URL.homeDirectory.appending(path: "Library/LaunchAgents/\(label).plist")

    private let service = SMAppService.agent(plistName: "\(label).plist")
    /// The agent's state as last read.
    private(set) var status: SMAppService.Status = .notRegistered
    private(set) var error: String?

    var on: Bool { status == .enabled || status == .requiresApproval }
    /// macOS waits for the person to allow herder in Login Items.
    var needsApproval: Bool { status == .requiresApproval }

    private init() { refresh() }

    func refresh() { status = service.status }

    /// Registers the agent, which starts the daemon; macOS may first ask to allow it in Login
    /// Items, which opens.
    func turnOn() {
        error = nil
        if FileManager.default.fileExists(atPath: Self.cliPlist.path) {
            error = "herder already runs here from `herder service install`. Run `herder service uninstall` in Terminal first."
            return
        }
        do {
            try service.register()
            Self.agentVersion = Self.version
        } catch {
            self.error = error.localizedDescription
        }
        refresh()
        if needsApproval { SMAppService.openSystemSettingsLoginItems() }
    }

    /// This app's build, and the one whose daemon the agent last started.
    private static let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleVersion") as? String ?? ""
    private static var agentVersion: String? {
        get { UserDefaults.standard.string(forKey: "thisMacAgentVersion") }
        set { UserDefaults.standard.set(newValue, forKey: "thisMacAgentVersion") }
    }

    /// Unregisters the agent, which stops the daemon and the sessions on this Mac.
    func turnOff() async {
        error = nil
        do {
            try await service.unregister()
        } catch {
            self.error = error.localizedDescription
        }
        refresh()
    }

    /// After an update replaced the app, and the daemon in it, restarts the daemon so it runs
    /// the new binary: launchd keeps the old one running until it exits.
    func restartIfUpdated() {
        guard Self.bundled, service.status == .enabled, Self.version != Self.agentVersion else { return }
        Self.agentVersion = Self.version
        let kickstart = Process()
        kickstart.executableURL = URL(filePath: "/bin/launchctl")
        kickstart.arguments = ["kickstart", "-k", "gui/\(getuid())/\(Self.label)"]
        try? kickstart.run()
    }

    /// The daemon's `herder://own` link, which makes the passkey here its owner: what
    /// `herder claim` prints.
    static func claimLink() async throws -> PairLink {
        let binary = Self.binary
        let output = try await Task.detached {
            let claim = Process()
            claim.executableURL = binary
            claim.arguments = ["claim"]
            let pipe = Pipe()
            claim.standardOutput = pipe
            claim.standardError = pipe
            try claim.run()
            let data = pipe.fileHandleForReading.readDataToEndOfFile()
            claim.waitUntilExit()
            return String(decoding: data, as: UTF8.self)
        }.value
        guard let link = pairLink(in: output) else {
            throw ThisMacClaimError(message: output.trimmingCharacters(in: .whitespacesAndNewlines))
        }
        return link
    }
}

/// `herder claim` printed no link: what it printed instead.
struct ThisMacClaimError: LocalizedError {
    let message: String
    var errorDescription: String? { message.isEmpty ? "herder claim printed no link" : message }
}

/// On a launch of the direct-download Mac app after an update, restarts its daemon on the new
/// binary.
@MainActor public func restartThisMacAgentIfUpdated() {
    guard ThisMacAgent.bundled else { return }
    ThisMacAgent.shared.restartIfUpdated()
}

/// The one switch that runs herder's daemon on this Mac; turning it off asks first.
struct RunAgentsHereRow: View {
    @State private var agent = ThisMacAgent.shared
    @State private var confirmingOff = false

    var body: some View {
        SettingRow(label: "Run agents on this Mac", hint: hint, saved: agent.error.map { SaveState.failed($0) }) {
            Toggle("Run agents on this Mac", isOn: Binding(get: { agent.on }, set: { on in
                if on { agent.turnOn() } else { confirmingOff = true }
            }))
            .labelsHidden()
            .toggleStyle(.settings)
            .accessibilityIdentifier("run-agents-here")
        }
        .task {
            // Follows Login Items, where the person allows it or turns it off.
            while !Task.isCancelled {
                agent.refresh()
                try? await Task.sleep(for: .seconds(2))
            }
        }
        .confirmationDialog("Stop running agents on this Mac?", isPresented: $confirmingOff) {
            Button("Stop", role: .destructive) { Task { await agent.turnOff() } }
        } message: {
            Text("herder stops on this Mac, and so do the sessions running here.")
        }
    }

    private var hint: String {
        if agent.needsApproval { return "Allow herder in System Settings › Login Items" }
        return agent.on ? "Starts at every login" : "Starts herder in the background"
    }
}
#endif
