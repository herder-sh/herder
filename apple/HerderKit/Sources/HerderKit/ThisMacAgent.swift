#if os(macOS)
import Foundation
import Herder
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

/// Welcome's last step after signing in, on the direct-download Mac app: whether this Mac runs
/// agents too. Run agents here turns the agent on, approves the daemon it starts with your
/// passkey, and links it to a hub you own, as Add › This Mac does; Not now leaves that switch
/// to Add › This Mac.
struct RunAgentsStep: View {
    let fleet: Fleet
    /// Ends Welcome.
    let done: () -> Void
    @State private var agent = ThisMacAgent.shared
    /// Bumped by Run agents here; the work runs while this step shows.
    @State private var attempt = 0
    @State private var running = false
    /// What it is doing, in one line.
    @State private var progress: String?
    @State private var problem: String?
    /// This Mac is yours, though not linked to your hub: Done goes on.
    @State private var approved = false

    var body: some View {
        WelcomePage(title: "Run agents on this Mac too?",
                    subtitle: "Sessions you start from your other devices can run here.",
                    hint: running || approved ? "" : "Uses \(Biometry.name) once.") {
            if running && agent.needsApproval {
                HStack(alignment: .firstTextBaseline, spacing: Space.p8) {
                    Text("Allow herder in System Settings › Login Items.")
                        .font(Theme.body).foregroundStyle(Theme.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                    Button("Open System Settings") { SMAppService.openSystemSettingsLoginItems() }
                        .buttonStyle(.secondary)
                        .controlSize(.small)
                }
                .accessibilityIdentifier("run-agents-login-items")
            } else if let progress {
                HStack(spacing: Space.p8) {
                    ProgressView().controlSize(.small)
                    Text(progress).font(Theme.body).foregroundStyle(Theme.secondary)
                }
                .accessibilityIdentifier("run-agents-progress")
            }
            if let problem {
                Callout(approved ? Tone.warning : Tone.danger,
                        title: approved ? "This Mac isn’t linked to your hub" : "Agents aren’t running here",
                        message: problem)
                    .accessibilityIdentifier("run-agents-problem")
            }
        } dock: {
            if approved {
                WelcomeButton(title: "Done", action: done)
                    .keyboardShortcut(.defaultAction)
                    .accessibilityIdentifier("run-agents-done")
            } else {
                WelcomeButton(title: "Not now", kind: .secondary, action: done)
                    .accessibilityIdentifier("run-agents-not-now")
                WelcomeButton(title: "Run agents here", busy: running) { attempt += 1 }
                    .disabled(running)
                    .keyboardShortcut(.defaultAction)
                    .accessibilityIdentifier("run-agents-here")
            }
        }
        .task(id: attempt) {
            guard attempt > 0 else { return }
            await run()
        }
    }

    /// Turns the agent on, waits for its daemon, approves it with your passkey and links it to
    /// your hub, then ends Welcome. Closing the passkey prompt leaves it to try again.
    private func run() async {
        running = true
        problem = nil
        defer {
            running = false
            progress = nil
        }
        if !agent.on {
            agent.turnOn()
            if let error = agent.error {
                problem = error
                return
            }
        }
        let hostId: HostId
        do {
            progress = "Starting herder on this Mac…"
            while !(await LocalHerder.listening()) {
                // Follows Login Items, where macOS may ask to allow herder first.
                agent.refresh()
                try await Task.sleep(for: .seconds(1))
            }
            progress = "Approving this Mac…"
            guard case .approve(let request) = try await ThisMacAgent.claimLink(), request.kind == .machine
            else { throw ThisMacClaimError(message: "") }
            guard let approvedHost = try await fleet.approve(request, with: passkeyAuthenticator()) else { return }
            hostId = approvedHost
        } catch {
            if !isCancelled(error) { problem = describe(error) }
            return
        }
        approved = true
        if !fleet.backupHubs(for: hostId).isEmpty {
            progress = "Linking this Mac to your hub…"
            do {
                try await fleet.linkToHub(hostId)
            } catch {
                problem = describe(error)
                return
            }
        }
        done()
    }
}
#endif
