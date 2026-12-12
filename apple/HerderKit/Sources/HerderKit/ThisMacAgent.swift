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
        kickstart.arguments = Self.kickstart
        try? kickstart.run()
    }

    /// `launchctl kickstart -k` of the agent: starts its daemon, or starts it again.
    nonisolated private static var kickstart: [String] { ["kickstart", "-k", "gui/\(getuid())/\(label)"] }

    /// Starts the daemon of an agent macOS has registered but that does not run: kickstarts it,
    /// and when launchd does not know the job, as when the record outlived an earlier copy of
    /// the app, registers the agent afresh.
    func recover() async {
        error = nil
        guard Self.bundled, service.status == .enabled else { return }
        let arguments = Self.kickstart
        let started = await Task.detached {
            let kickstart = Process()
            kickstart.executableURL = URL(filePath: "/bin/launchctl")
            kickstart.arguments = arguments
            kickstart.standardOutput = FileHandle.nullDevice
            kickstart.standardError = FileHandle.nullDevice
            guard (try? kickstart.run()) != nil else { return false }
            kickstart.waitUntilExit()
            return kickstart.terminationStatus == 0
        }.value
        if started { return }
        try? await service.unregister()
        do {
            try service.register()
            Self.agentVersion = Self.version
        } catch {
            self.error = error.localizedDescription
        }
        refresh()
    }

    /// Why the daemon does not answer, in one line: what macOS says of the agent, else the
    /// daemon's last error in its log.
    func whyNotAnswering() -> String {
        refresh()
        switch status {
        case .requiresApproval:
            return "Allow herder in System Settings › Login Items."
        case .notRegistered, .notFound:
            return "macOS didn’t register herder to run in the background. Try again, or restart this Mac first."
        default:
            return Self.lastLoggedError() ?? "herder started but isn’t answering."
        }
    }

    /// The daemon's own log, as `settle_app_agent` (herder-daemon) opens it.
    private static let log = URL.homeDirectory.appending(path: "Library/Logs/herder/daemon.log")

    /// The last error among the last lines of the daemon's log: a tracing ERROR line, or the
    /// `herder: …` line it prints when it exits on one.
    private static func lastLoggedError() -> String? {
        guard let handle = try? FileHandle(forReadingFrom: log) else { return nil }
        defer { try? handle.close() }
        let end = (try? handle.seekToEnd()) ?? 0
        try? handle.seek(toOffset: end > 8192 ? end - 8192 : 0)
        guard let data = try? handle.readToEnd() else { return nil }
        let lines = String(decoding: data, as: UTF8.self).split(separator: "\n").suffix(40)
        guard let line = lines.last(where: { $0.hasPrefix("herder: ") || $0.contains(" ERROR ") })
        else { return nil }
        return line.trimmingCharacters(in: .whitespaces)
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

/// Welcome's last step after signing in, on the direct-download Mac app: this Mac runs agents
/// too, with nothing to choose. It turns the agent on, approves the daemon it starts with your
/// passkey, which links it to your hub and lets your other devices in (herder-client-core),
/// then says so in one line. Skip leaves that switch to Add › This Mac.
struct RunAgentsStep: View {
    let fleet: Fleet
    /// Ends Welcome.
    let done: () -> Void
    @State private var agent = ThisMacAgent.shared
    /// Bumped by Try Again; the work runs while this step shows.
    @State private var attempt = 0
    @State private var running = false
    /// What it is doing, in one line.
    @State private var progress: String?
    @State private var problem: String?
    /// This Mac runs agents and is yours.
    @State private var approved = false

    var body: some View {
        WelcomePage(title: approved ? "You’re all set" : "Setting up this Mac",
                    subtitle: approved ? Self.doneLine : "Sessions you start from your other devices can run here.",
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
                Callout(Tone.danger, title: "Agents aren’t running here", message: problem)
                    .accessibilityIdentifier("run-agents-problem")
            }
            if approved { InstallCommandLineToolButton() }
        } dock: {
            if approved {
                WelcomeButton(title: "Done", action: done)
                    .keyboardShortcut(.defaultAction)
                    .accessibilityIdentifier("run-agents-done")
            } else if !running {
                WelcomeButton(title: "Skip", kind: .secondary, action: done)
                    .accessibilityIdentifier("run-agents-not-now")
                WelcomeButton(title: "Try Again") { attempt += 1 }
                    .keyboardShortcut(.defaultAction)
                    .accessibilityIdentifier("run-agents-here")
            }
        }
        .task(id: attempt) { await run() }
    }

    /// How long the daemon may take to answer before this step says why it does not.
    private static let patience = Duration.seconds(15)

    /// The one line Welcome ends with.
    static let doneLine = "This Mac runs agents too. You can turn it off on its page."

    /// Turns the agent on, waits for its daemon and approves it with your passkey. Closing the
    /// passkey prompt leaves it to try again.
    private func run() async {
        running = true
        problem = nil
        defer {
            running = false
            progress = nil
        }
        agent.refresh()
        if !agent.on {
            agent.turnOn()
            if let error = agent.error {
                problem = error
                return
            }
        } else if !(await LocalHerder.listening()) {
            // Registered but not running, as when macOS kept the record of an earlier copy.
            await agent.recover()
            if let error = agent.error {
                problem = error
                return
            }
        }
        do {
            progress = "Starting herder on this Mac…"
            var deadline = ContinuousClock.now + Self.patience
            while !(await LocalHerder.listening()) {
                // Follows Login Items, where macOS may ask to allow herder first: waiting for
                // the person does not count.
                agent.refresh()
                if agent.needsApproval { deadline = ContinuousClock.now + Self.patience }
                if ContinuousClock.now > deadline {
                    problem = agent.whyNotAnswering()
                    return
                }
                try await Task.sleep(for: .seconds(1))
            }
            // Already yours, as after Skip and Add › This Mac.
            let local = { (address: String) in MachineRow.isLocal(address, names: MachineRow.loopback) }
            if fleet.machines.contains(where: { $0.addresses.contains(where: local) }) {
                approved = true
                return
            }
            progress = "Approving this Mac…"
            guard case .approve(let request) = try await ThisMacAgent.claimLink(), request.kind == .machine
            else { throw ThisMacClaimError(message: "") }
            guard try await fleet.approve(request, with: passkeyAuthenticator()) != nil else { return }
        } catch {
            if !isCancelled(error) { problem = describe(error) }
            return
        }
        approved = true
    }
}
#endif
