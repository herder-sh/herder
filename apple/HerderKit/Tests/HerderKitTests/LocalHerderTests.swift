import Herder
@testable import HerderKit
import Testing

/// herder on this Mac not running is said, and the app's own route to the hub doesn't stand
/// for it (#1705).
struct LocalHerderTests {
    /// A daemon that announced itself and doesn't answer is down, as is one installed whose
    /// port doesn't answer; going through it, or answering, is running; nothing set up is not
    /// down.
    @Test func localHerderIsDownWhenSetUpAndNotAnswering() {
        let down = GatewayState.down(hostId: "this-mac", error: "connection refused")
        #expect(LocalHerderState.of(gateway: down, installed: false, listening: false) == .down)
        // Started again, it answers before a connection goes through it.
        #expect(LocalHerderState.of(gateway: down, installed: true, listening: true) == .running)
        #expect(LocalHerderState.of(gateway: .through(hostId: "this-mac"), installed: true, listening: false) == .running)
        #expect(LocalHerderState.of(gateway: .direct, installed: true, listening: false) == .down)
        #expect(LocalHerderState.of(gateway: .direct, installed: true, listening: true) == .running)
        #expect(LocalHerderState.of(gateway: .direct, installed: false, listening: true) == .running)
        #expect(LocalHerderState.of(gateway: .direct, installed: false, listening: false) == LocalHerderState.notSetUp)
    }

    /// The hub's row doesn't say Connected for the app's own route while herder on this Mac
    /// is down.
    @Test func theHubReachedOnTheAppsOwnRouteIsNotConnectedForThisMac() {
        #expect(LocalHerderState.running.hubStatus(.connected) == "Connected")
        #expect(LocalHerderState.notSetUp.hubStatus(.connected) == "Connected")
        let down = LocalHerderState.down.hubStatus(.connected)
        #expect(!down.hasPrefix("Connected"))
        #expect(down.contains("herder on this Mac isn’t on it"))
        #expect(LocalHerderState.down.hubStatus(.disconnected(error: "unreachable")) == "Offline")
    }

    /// Start restarts a Terminal install, installs one where the app runs none of its own,
    /// and otherwise starts the app's agent; only the registered agent starts by itself.
    @Test func startFitsHowHerderIsInstalledHere() {
        #expect(LocalHerderStart.choose(bundled: true, agent: .off, terminalInstall: true) == .service("restart"))
        #expect(LocalHerderStart.choose(bundled: false, agent: .off, terminalInstall: true) == .service("restart"))
        #expect(LocalHerderStart.choose(bundled: false, agent: .off, terminalInstall: false) == .service("install"))
        #expect(LocalHerderStart.choose(bundled: true, agent: .enabled, terminalInstall: false) == .recoverAgent)
        #expect(LocalHerderStart.choose(bundled: true, agent: .off, terminalInstall: false) == .registerAgent)
        #expect(LocalHerderStart.choose(bundled: true, agent: .requiresApproval, terminalInstall: false) == .openLoginItems)
        #expect(LocalHerderStart.recoverAgent.automatic)
        #expect(!LocalHerderStart.registerAgent.automatic)
        #expect(!LocalHerderStart.service("restart").automatic)
        #expect(!LocalHerderStart.openLoginItems.automatic)
    }
}
