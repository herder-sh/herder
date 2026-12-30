import Foundation
import Herder
import SwiftUI
#if os(macOS)
import ServiceManagement
#endif

/// Whether herder's daemon on this Mac runs, as the app finds it (#1705). While it doesn't,
/// the app still reaches the hub on its own route (herder-client-core's `GatewayState.down`),
/// which must not read as this Mac being on the hub: browser sign-ins and the hub's relays to
/// this Mac go through its daemon.
enum LocalHerderState: Equatable {
    /// It answers, or the app goes through it.
    case running
    /// No herder of the user's is set up on this Mac.
    case notSetUp
    /// It is set up here but doesn't answer on its port.
    case down

    /// `gateway` is client-core's, `installed` whether a LaunchAgent runs herder here (the
    /// app's or `herder service install`'s), `listening` whether herder's port answers on
    /// loopback. One going through is up; one that announced itself is down until its port
    /// answers again, as client-core says it down until a connection next goes through it.
    static func of(gateway: GatewayState, installed: Bool, listening: Bool) -> LocalHerderState {
        switch gateway {
        case .through: .running
        case .down: listening ? .running : .down
        case .direct: listening ? .running : installed ? .down : .notSetUp
        }
    }

    /// A hub's connection, as its row says it: the app reaching a hub on its own while this
    /// Mac's herder is down is not this Mac being connected.
    func hubStatus(_ connection: ConnectionState) -> String {
        if self == .down && connection == .connected {
            return "This app reaches it, but herder on this Mac isn’t on it"
        }
        return MachinesView.status(connection)
    }
}

/// What Start does for a herder on this Mac that isn't running.
enum LocalHerderStart: Equatable {
    /// macOS waits for the person to allow herder in Login Items: open them.
    case openLoginItems
    /// The app's agent is registered but its daemon doesn't run: start it again
    /// (`ThisMacAgent.recover`).
    case recoverAgent
    /// Register the app's agent (`ThisMacAgent.turnOn`).
    case registerAgent
    /// Run `herder service <action>`: "restart" for a Terminal install, "install" where none is.
    case service(String)

    /// The agent's state as `ThisMacAgent` reads it.
    enum Agent: Equatable { case enabled, requiresApproval, off }

    /// `bundled` is the direct-download app, which runs herder as its own agent;
    /// `terminalInstall` whether `herder service install`'s LaunchAgent is there, which
    /// the app's agent never replaces without Switch.
    static func choose(bundled: Bool, agent: Agent, terminalInstall: Bool) -> LocalHerderStart {
        if terminalInstall { return .service("restart") }
        guard bundled else { return .service("install") }
        switch agent {
        case .requiresApproval: return .openLoginItems
        case .enabled: return .recoverAgent
        case .off: return .registerAgent
        }
    }

    /// Whether the app starts it by itself, once per run: only its own agent, registered and
    /// simply not running. Anything else waits for Start.
    var automatic: Bool { self == .recoverAgent }
}

#if os(macOS)
/// herder on this Mac, watched while the app runs: This Mac's page and the Hub overview say
/// when it isn't running, and the hub's row doesn't read as Connected for it.
@MainActor @Observable
final class LocalHerderWatch {
    static let shared = LocalHerderWatch()

    private(set) var state = LocalHerderState.running
    /// The daemon's last logged error while it is down (`ThisMacAgent.lastLoggedError`), or
    /// why Start failed.
    private(set) var problem: String?
    private(set) var starting = false
    /// Whether the app started its agent once by itself this run.
    private var startedOnce = false
    private var watcher: Task<Void, Never>?

    private init() {}

    /// Watches `fleet`'s gateway and herder's port every few seconds, from the first call on.
    func watch(_ fleet: Fleet) {
        guard watcher == nil else { return }
        watcher = Task { [weak self] in
            while !Task.isCancelled {
                await self?.check(fleet)
                try? await Task.sleep(for: .seconds(5))
            }
        }
    }

    private func check(_ fleet: Fleet) async {
        let gateway = fleet.client.gateway()
        let agent = ThisMacAgent.shared
        agent.refresh()
        let installed = agent.on || ThisMacAgent.terminalPlistExists
        // The port is asked only when the gateway doesn't go through it.
        var listening = false
        if case .through = gateway {} else { listening = await LocalHerder.listening() }
        let found = LocalHerderState.of(gateway: gateway, installed: installed, listening: listening)
        if found != state {
            state = found
            problem = found == .down ? ThisMacAgent.lastLoggedError() : nil
        }
        if found == .down, !startedOnce, !starting, Self.chosen.automatic {
            startedOnce = true
            await start()
        }
    }

    /// What Start does here and now.
    private static var chosen: LocalHerderStart {
        let agent = ThisMacAgent.shared
        let state: LocalHerderStart.Agent = agent.needsApproval ? .requiresApproval
            : agent.status == .enabled ? .enabled : .off
        return .choose(bundled: ThisMacAgent.bundled, agent: state, terminalInstall: ThisMacAgent.terminalPlistExists)
    }

    /// Starts herder on this Mac and waits for it to answer, saying why when it doesn't.
    func start() async {
        guard !starting else { return }
        starting = true
        defer { starting = false }
        problem = nil
        let agent = ThisMacAgent.shared
        agent.refresh()
        let failed: String?
        let start = Self.chosen
        switch start {
        case .openLoginItems:
            SMAppService.openSystemSettingsLoginItems()
            return
        case .recoverAgent:
            await agent.recover()
            failed = agent.error
        case .registerAgent:
            agent.turnOn()
            failed = agent.error
        case .service(let action):
            failed = await ThisMacAgent.service(action)
        }
        if let failed {
            problem = failed
            return
        }
        let deadline = ContinuousClock.now + .seconds(15)
        while !(await LocalHerder.listening()) {
            if case .service = start {
                if ContinuousClock.now > deadline {
                    problem = ThisMacAgent.lastLoggedError() ?? "herder started but isn’t answering."
                    return
                }
            } else {
                agent.refresh()
                // macOS asks to allow herder in Login Items first, which is the person's to do.
                if agent.needsApproval {
                    problem = "Allow herder in System Settings › Login Items."
                    return
                }
                if ContinuousClock.now > deadline {
                    problem = agent.whyNotAnswering()
                    return
                }
            }
            try? await Task.sleep(for: .seconds(1))
        }
        state = .running
    }
}

/// The calm line This Mac's page and the Hub overview show while herder on this Mac isn't
/// running: what is wrong, the daemon's last error under it, and Start.
// screen: local-herder-down
struct LocalHerderDownCard: View {
    @State private var watch = LocalHerderWatch.shared

    var body: some View {
        if watch.state == .down {
            VStack(alignment: .leading, spacing: Space.p4) {
                HStack(alignment: .firstTextBaseline, spacing: Space.p12) {
                    Text(Self.line)
                        .font(Theme.body).foregroundStyle(Theme.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: Space.p8)
                    if watch.starting {
                        ProgressView().controlSize(.small)
                    } else {
                        Button("Start") { Task { await watch.start() } }
                            .buttonStyle(.secondary)
                            .controlSize(.small)
                            .accessibilityIdentifier("local-herder-start")
                    }
                }
                if let problem = watch.problem {
                    Text(problem)
                        .font(Theme.meta).foregroundStyle(Theme.tertiary)
                        .textSelection(.enabled)
                        .fixedSize(horizontal: false, vertical: true)
                        .accessibilityIdentifier("local-herder-problem")
                }
            }
            .accessibilityIdentifier("local-herder-down")
        }
    }

    static let line = "herder on this Mac isn’t running."
}
#endif
