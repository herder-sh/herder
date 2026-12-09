import Foundation
import MultipeerConnectivity
#if os(iOS)
import UIKit
#endif

/// `NearbyTransport` over Multipeer Connectivity: Bluetooth and peer-to-peer Wi-Fi, no server.
/// A device of yours advertises while Add a device is open and accepts every invitation, as the
/// request itself waits on your approval; a new device browses and invites each device it finds.
/// Sessions require Multipeer's encryption; the link is sealed again on top (`NearbyAgreement`).
final class MultipeerTransport: NSObject, NearbyTransport, @unchecked Sendable {
    enum Role { case listen, search }

    private let role: Role
    private let me: MCPeerID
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
    }

    /// `name` is this device's, as the other shows it.
    init(_ role: Role, name: String) {
        self.role = role
        // Multipeer takes at most 63 bytes of UTF-8.
        var name = name.isEmpty ? "herder" : name
        while name.utf8.count > 63 { name.removeLast() }
        me = MCPeerID(displayName: name)
    }

    func start(_ events: @escaping @MainActor @Sendable (NearbyEvent) -> Void) {
        let session = MCSession(peer: me, securityIdentity: nil, encryptionPreference: .required)
        session.delegate = self
        var advertiser: MCNearbyServiceAdvertiser?
        var browser: MCNearbyServiceBrowser?
        switch role {
        case .listen:
            advertiser = MCNearbyServiceAdvertiser(peer: me, discoveryInfo: nil, serviceType: Nearby.service)
            advertiser?.delegate = self
        case .search:
            browser = MCNearbyServiceBrowser(peer: me, serviceType: Nearby.service)
            browser?.delegate = self
        }
        locked { $0 = Running(session: session, advertiser: advertiser, browser: browser, events: events) }
        advertiser?.startAdvertisingPeer()
        browser?.startBrowsingForPeers()
    }

    func send(_ data: Data, to peer: NearbyPeer) {
        let (session, id) = locked { ($0.session, $0.peers[peer.id]) }
        guard let session, let id else { return }
        // A peer gone meanwhile is reported as lost; nothing else to do here.
        try? session.send(data, toPeers: [id], with: .reliable)
    }

    func stop() {
        let running = locked { running in
            defer { running = Running() }
            return running
        }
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
}

extension MultipeerTransport: MCSessionDelegate {
    func session(_ session: MCSession, peer peerID: MCPeerID, didChange change: MCSessionState) {
        guard current(session) else { return }
        switch change {
        case .connected: report(.connected(peer(peerID)))
        case .notConnected: report(.lost(peer(peerID)))
        case .connecting: break
        @unknown default: break
        }
    }

    func session(_ session: MCSession, didReceive data: Data, fromPeer peerID: MCPeerID) {
        guard current(session) else { return }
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
        invitationHandler(session != nil, session)
    }

    func advertiser(_ advertiser: MCNearbyServiceAdvertiser, didNotStartAdvertisingPeer error: any Error) {
        report(.failed(Self.unavailable(error)))
    }
}

extension MultipeerTransport: MCNearbyServiceBrowserDelegate {
    func browser(_ browser: MCNearbyServiceBrowser, foundPeer peerID: MCPeerID, withDiscoveryInfo info: [String: String]?) {
        guard let session = locked({ $0.browser === browser ? $0.session : nil }) else { return }
        browser.invitePeer(peerID, to: session, withContext: nil, timeout: 30)
    }

    func browser(_ browser: MCNearbyServiceBrowser, lostPeer peerID: MCPeerID) {}

    func browser(_ browser: MCNearbyServiceBrowser, didNotStartBrowsingForPeers error: any Error) {
        report(.failed(Self.unavailable(error)))
    }
}

extension MultipeerTransport {
    private static func unavailable(_ error: any Error) -> String {
        "Can’t look for devices nearby: \(error.localizedDescription). Allow herder Local Network access in Settings, then try again."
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
