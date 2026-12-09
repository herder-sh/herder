import CryptoKit
import Foundation
import Herder

extension Fleet {
    /// Signs in to the fake daemons that UI tests, screenshot and profile runs launch the app
    /// against: the machines of the `herder://fleet` links in `HERDER_FAKE_FLEET`, separated by
    /// whitespace, as the person whose recorded passkey `HERDER_FAKE_PASSKEY` holds, as
    /// `fake_daemon` prints both. A machine this device has already is skipped.
    func joinFakeFleet() async {
        let environment = ProcessInfo.processInfo.environment
        guard let links = environment["HERDER_FAKE_FLEET"],
              let passkey = environment["HERDER_FAKE_PASSKEY"].flatMap(RecordedPasskey.init)
        else { return }
        let known = Set(client.machines().map(\.fingerprint))
        for link in links.split(whereSeparator: \.isWhitespace).map(String.init) {
            guard let parsed = try? parseFleetLink(link: link) else { continue }
            for machine in parsed.machines where !known.contains(machine.fingerprint) {
                _ = try? await Self.signIn(client, hosts: machine.hosts, fingerprint: machine.fingerprint,
                                          passkeys: parsed.person.passkeys, with: passkey)
            }
        }
    }

    /// Signs `client` in to the machine at `hosts` with a recorded passkey, as
    /// `signIn(hosts:fingerprint:passkeys:with:)` does, but away from the main actor: the machine
    /// refuses a challenge left unanswered for `PASSKEY_CHALLENGE_SECS` (60 s), and a parallel test
    /// run can keep the main actor busy longer than that.
    @concurrent nonisolated static func signIn(_ client: Client, hosts: [String], fingerprint: String,
                                              passkeys: [String] = [], with passkey: RecordedPasskey) async throws -> HostId {
        let pending = try await client.signIn(hosts: hosts, fingerprint: fingerprint, passkeys: passkeys)
        let (challenge, credentials) = try decoded(pending.challenge())
        let assertion = try passkey.signed(challenge, allowing: credentials)
        return try await pending.finish(signIn: .passkey(assertion: assertion)).hostId
    }
}

/// A recorded test passkey, as `fake_daemon` prints it: `<credential id>.<PKCS#8 key>.<user
/// handle>`, each base64url. It signs without Face ID, and only on the fake fleet.
struct RecordedPasskey: Authenticator {
    let credentialId: Data
    let key: P256.Signing.PrivateKey
    let userHandle: Data

    init?(_ exported: String) {
        let parts = exported.split(separator: ".").map(String.init)
        guard parts.count == 3,
              let credentialId = Data(base64URL: parts[0]),
              let der = Data(base64URL: parts[1]),
              let key = try? P256.Signing.PrivateKey(derRepresentation: der),
              let userHandle = Data(base64URL: parts[2])
        else { return nil }
        (self.credentialId, self.key, self.userHandle) = (credentialId, key, userHandle)
    }

    func register(name: String, userId: Data, challenge: Data) async throws -> PasskeyRegistration {
        throw HerderError.Local(detail: "a recorded passkey creates no other")
    }

    func assert(challenge: Data, allowing credentials: [Data]) async throws -> PasskeyAssertion {
        try signed(challenge, allowing: credentials)
    }

    /// `assert`, on any actor.
    nonisolated func signed(_ challenge: Data, allowing credentials: [Data]) throws -> PasskeyAssertion {
        if let error = notAllowed(credentialId, credentials) { throw error }
        return try SoftwareSigning.assertion(key: key, credentialId: credentialId, userHandle: userHandle, challenge: challenge)
    }
}
