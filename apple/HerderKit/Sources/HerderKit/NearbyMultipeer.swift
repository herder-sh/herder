import Foundation
import MultipeerConnectivity
#if os(iOS)
import UIKit
#endif

/// `NearbyTransport` over Multipeer Connectivity: Bluetooth and peer-to-peer Wi-Fi, no server.
/// A device of yours advertises while herder is in the foreground and accepts every invitation,
/// as the request itself waits on your approval; a new device browses and invites each device it
/// finds, and invites it again while a connection fails, as Multipeer's first attempt often does.
/// Sessions require Multipeer's encryption; the link is sealed again on top (`NearbyAgreement`).
/// Every step goes to `Nearby.log`.
final class MultipeerTransport: NSObject, NearbyTransport, @unchecked Sendable {
    enum Role { case listen, search }

    /// How long one invitation waits for the other side.
    private static let inviteTimeout: TimeInterval = 8
    /// How long after a failed connection a found peer is invited again.
    private static let reinviteAfter: TimeInterval = 1
    /// How many times a message that did not go is sent again, a second apart.
    private static let resends = 3

    private let role: Role
    private let me: MCPeerID
    /// The Bonjour service it advertises or browses for: `Nearby.service`, or a test's own.
    private let service: String
    /// Guards `running`, touched from Multipeer's queues and the main actor.
    private let lock = NSLock()
    private var running = Running()

    private struct Running {
        var session: MCSession?
        var advertiser: MCNearbyServiceAdvertiser?
        var browser: MCNearbyServiceBrowser?
        var events: (@MainActor @Sendable (NearbyEvent) -> Void)?
        /// Each peer seen, by the id `NearbyPeer` carries.
        var peers: [String: MCPeerID] = [:]
        /// The peers the browser sees now, to invite again while their connection fails.
        var found: Set<MCPeerID> = []
        /// The peers connected now: only they are reported lost.
        var connected: Set<MCPeerID> = []
        /// Which start this is, so a resend or an invitation queued in one does nothing in a later one.
        var run = 0
    }

    /// `name` is this device's, as the other shows it. `service` is a test's own, so it never
    /// meets a real device of yours.
    init(_ role: Role, name: String, service: String = Nearby.service) {
        self.role = role
        self.service = service
        // Multipeer takes at most 63 bytes of UTF-8.
        var name = name.isEmpty ? "herder" : name
        while name.utf8.count > 63 { name.removeLast() }
        me = MCPeerID(displayName: name)
    }

    private var side: String { role == .listen ? "listen" : "search" }

    func start(_ events: @escaping @MainActor @Sendable (NearbyEvent) -> Void) {
        let session = MCSession(peer: me, securityIdentity: nil, encryptionPreference: .required)
        session.delegate = self
        var advertiser: MCNearbyServiceAdvertiser?
        var browser: MCNearbyServiceBrowser?
        switch role {
        case .listen:
            advertiser = MCNearbyServiceAdvertiser(peer: me, discoveryInfo: nil, serviceType: service)
            advertiser?.delegate = self
        case .search:
            browser = MCNearbyServiceBrowser(peer: me, serviceType: service)
            browser?.delegate = self
        }
        locked { $0 = Running(session: session, advertiser: advertiser, browser: browser, events: events, run: $0.run + 1) }
        Nearby.log.info("\(self.side, privacy: .public): start, service \(self.service, privacy: .public)")
        advertiser?.startAdvertisingPeer()
        browser?.startBrowsingForPeers()
    }

    func send(_ data: Data, to peer: NearbyPeer) {
        send(data, to: peer.id, run: locked { $0.run }, tries: Self.resends)
    }

    /// Sends `data` to the peer of `key`, and again a second later while it does not go: a peer
    /// reported connected can refuse a message for a moment, before its own side has the
    /// connection. Nothing goes once `run` has stopped.
    private func send(_ data: Data, to key: String, run: Int, tries: Int) {
        let (session, id) = locked { $0.run == run ? ($0.session, $0.peers[key]) : (nil, nil) }
        guard let session, let id else {
            Nearby.log.error("\(self.side, privacy: .public): nothing sent, the peer is unknown or stopped")
            return
        }
        do {
            try session.send(data, toPeers: [id], with: .reliable)
            Nearby.log.info("\(self.side, privacy: .public): sent \(data.count, privacy: .public) bytes")
        } catch {
            Nearby.log.error("\(self.side, privacy: .public): send failed, \(tries, privacy: .public) tries left: \(error.localizedDescription, privacy: .public)")
            guard tries > 0 else { return }
            DispatchQueue.main.asyncAfter(deadline: .now() + 1) { [weak self] in
                self?.send(data, to: key, run: run, tries: tries - 1)
            }
        }
    }

    func stop() {
        let running = locked { running in
            defer { running = Running(run: running.run + 1) }
            return running
        }
        guard running.session != nil else { return }
        Nearby.log.info("\(self.side, privacy: .public): stop")
        running.advertiser?.stopAdvertisingPeer()
        running.browser?.stopBrowsingForPeers()
        running.session?.disconnect()
    }

    private func locked<Result>(_ body: (inout Running) -> Result) -> Result {
        lock.withLock { body(&running) }
    }

    /// `id` as a `NearbyPeer`, remembered so a message can go back to it.
    private func peer(_ id: MCPeerID) -> NearbyPeer {
        let key = "\(id.hash)-\(id.displayName)"
        locked { $0.peers[key] = id }
        return NearbyPeer(id: key, name: id.displayName)
    }

    /// Hands `event` to the listener on the main actor, while this transport runs.
    private func report(_ event: NearbyEvent) {
        guard let events = locked({ $0.events }) else { return }
        // In the order Multipeer reported them: a peer's connection before its messages.
        DispatchQueue.main.async { MainActor.assumeIsolated { events(event) } }
    }

    /// Whether `session` is the running one, not one stopped since.
    private func current(_ session: MCSession) -> Bool {
        locked { $0.session === session }
    }

    /// Invites the peer of `key` to the running session, while the browser still sees it and it
    /// is not connected. Nothing happens once `run` has stopped.
    private func invite(_ key: String, run: Int) {
        let (browser, session, id) = locked { running -> (MCNearbyServiceBrowser?, MCSession?, MCPeerID?) in
            guard running.run == run, let id = running.peers[key], running.found.contains(id),
                  !running.connected.contains(id) else { return (nil, nil, nil) }
            return (running.browser, running.session, id)
        }
        guard let browser, let session, let id else { return }
        Nearby.log.info("search: inviting a peer, \(Self.inviteTimeout, privacy: .public) s")
        browser.invitePeer(id, to: session, withContext: nil, timeout: Self.inviteTimeout)
    }
}

extension MultipeerTransport: MCSessionDelegate {
    func session(_ session: MCSession, peer peerID: MCPeerID, didChange change: MCSessionState) {
        guard current(session) else { return }
        switch change {
        case .connected:
            Nearby.log.info("\(self.side, privacy: .public): connected")
            locked { _ = $0.connected.insert(peerID) }
            report(.connected(peer(peerID)))
        case .notConnected:
            let was = locked { $0.connected.remove(peerID) != nil }
            if was {
                Nearby.log.error("\(self.side, privacy: .public): disconnected")
                report(.lost(peer(peerID)))
            } else {
                // A connection that never came up: Multipeer's first attempt often fails, so the
                // new device asks again while it still sees the peer.
                Nearby.log.error("\(self.side, privacy: .public): connecting failed")
                guard role == .search else { return }
                let key = peer(peerID).id, run = locked { $0.run }
                DispatchQueue.main.asyncAfter(deadline: .now() + Self.reinviteAfter) { [weak self] in
                    self?.invite(key, run: run)
                }
            }
        case .connecting:
            Nearby.log.info("\(self.side, privacy: .public): connecting")
        @unknown default: break
        }
    }

    func session(_ session: MCSession, didReceive data: Data, fromPeer peerID: MCPeerID) {
        guard current(session) else { return }
        Nearby.log.info("\(self.side, privacy: .public): received \(data.count, privacy: .public) bytes")
        report(.received(data, from: peer(peerID)))
    }

    func session(_ session: MCSession, didReceive stream: InputStream, withName streamName: String, fromPeer peerID: MCPeerID) {
        stream.close()
    }

    func session(_ session: MCSession, didStartReceivingResourceWithName resourceName: String, fromPeer peerID: MCPeerID,
                 with progress: Progress) {
        progress.cancel()
    }

    func session(_ session: MCSession, didFinishReceivingResourceWithName resourceName: String, fromPeer peerID: MCPeerID,
                 at localURL: URL?, withError error: (any Error)?) {}
}

extension MultipeerTransport: MCNearbyServiceAdvertiserDelegate {
    func advertiser(_ advertiser: MCNearbyServiceAdvertiser, didReceiveInvitationFromPeer peerID: MCPeerID,
                    withContext context: Data?, invitationHandler: @escaping (Bool, MCSession?) -> Void) {
        // Joining the session shows nothing yet: the request waits on the person's approval.
        let session = locked { $0.advertiser === advertiser ? $0.session : nil }
        Nearby.log.info("listen: invitation, \(session != nil ? "accepted" : "refused, stopped", privacy: .public)")
        invitationHandler(session != nil, session)
        if session != nil { report(.found(peer(peerID))) }
    }

    func advertiser(_ advertiser: MCNearbyServiceAdvertiser, didNotStartAdvertisingPeer error: any Error) {
        Nearby.log.error("listen: advertising failed: \(String(describing: error), privacy: .public)")
        report(.failed(Self.unavailable(error)))
    }
}

extension MultipeerTransport: MCNearbyServiceBrowserDelegate {
    func browser(_ browser: MCNearbyServiceBrowser, foundPeer peerID: MCPeerID, withDiscoveryInfo info: [String: String]?) {
        let running = locked { running in
            guard running.browser === browser else { return false }
            running.found.insert(peerID)
            return true
        }
        guard running else { return }
        Nearby.log.info("search: found a peer")
        let found = peer(peerID)
        report(.found(found))
        invite(found.id, run: locked { $0.run })
    }

    func browser(_ browser: MCNearbyServiceBrowser, lostPeer peerID: MCPeerID) {
        Nearby.log.info("search: the browser lost a peer")
        locked { running in
            if running.browser === browser { running.found.remove(peerID) }
        }
    }

    func browser(_ browser: MCNearbyServiceBrowser, didNotStartBrowsingForPeers error: any Error) {
        Nearby.log.error("search: browsing failed: \(String(describing: error), privacy: .public)")
        report(.failed(Self.unavailable(error)))
    }
}

extension MultipeerTransport {
    private static func unavailable(_ error: any Error) -> String {
        "Can’t look for devices nearby: \(error.localizedDescription). Allow herder Local Network access in "
            + "Settings › Privacy & Security › Local Network, then try again."
    }

    /// This device's name, as a device nearby shows it: the Mac's computer name; on iOS, which
    /// gives apps only its model, "iPhone" or "iPad".
    @MainActor static var deviceName: String {
        #if os(macOS)
        Host.current().localizedName ?? "Mac"
        #else
        UIDevice.current.name
        #endif
    }
}
