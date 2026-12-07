import Foundation
import Herder
@testable import HerderKit
import Testing

/// What a removal asks first: the object by its identity, where it goes from, what is lost, and
/// a name to type where nothing brings it back across the fleet.
@MainActor struct DestructiveConfirmationTests {
    private let now = Date(timeIntervalSince1970: 1_800_000_000)

    private func action(_ scope: Scope, recovery: String?) -> DestructiveAction {
        DestructiveAction(verb: "Remove", object: "MCP server", identity: "linear", scope: scope, recovery: recovery) { nil }
    }

    @Test func aRemovalNamesItsObjectAndScopeInTheQuestionAndTheButton() {
        let one = action(.machine("trash-can-01"), recovery: "Add it again.")
        #expect(one.title == "Remove MCP server linear from trash-can-01?")
        #expect(one.confirmTitle == "Remove from trash-can-01")
        #expect(action(.hub(""), recovery: nil).title == "Remove MCP server linear from the hub?")
    }

    @Test func whatCannotBeUndoneOrReachesSeveralMachinesIsTypedFirst() {
        #expect(!action(.machine("trash-can-01"), recovery: "Add it again.").needsTyping)
        #expect(!action(.device, recovery: "Pair again.").needsTyping)
        #expect(action(.machine("trash-can-01"), recovery: nil).needsTyping)
        #expect(action(.allMachines, recovery: "Add it again.").needsTyping)
        let hub = action(.hub("home-hub"), recovery: "Add it again.")
        #expect(hub.needsTyping)
        #expect(!hub.confirms("line"))
        #expect(hub.confirms(" LINEAR\n"))
    }

    @Test func theHubPageAsksTheSameAsTheProvidersList() {
        let login = ProviderLogin(name: "claude-sam.security@example.com.json", provider: "claude", label: "Sam Secutity",
                                  email: "sam.security@example.com", pin: "security", state: .active, until: nil,
                                  message: nil)
        let asked = HubPage.removal(of: login, hub: "home-hub") { nil }
        #expect(asked.title == "Delete hub login sam.security@example.com from hub home-hub?")
        #expect(asked.detail == "Sam Secutity")
        #expect(asked.needsTyping)
        #expect(asked.irreversible
                == "The sign-in is deleted. To use sam.security@example.com again, someone has to sign in to Claude again.")
    }

    @Test func aSecretsValueIsGoneForGoodSoItsNameIsTyped() {
        let secret = SecretInfo(set: "prod", name: "STRIPE_KEY", description: "", updatedAt: "2026-12-01T00:00:00Z")
        let asked = HubPage.Deleting.secret(secret).action(hub: "home-hub") { nil }
        #expect(asked.title == "Delete secret STRIPE_KEY from hub home-hub?")
        #expect(asked.detail == "In the set prod")
        #expect(asked.recovery == nil)
        #expect(asked.needsTyping)
        #expect(asked.irreversible == "Its value is deleted. To use it again, someone has to enter the value again.")
    }

    @Test func twoPasskeysOrDevicesOfOneKindReadApart() {
        let first = You.Passkey(key: PasskeyKey(credentialId: "7Q2FAAAAAAAAK9F9", publicKey: "pk",
                                                aaguid: "bada5566-a7aa-401f-bd96-45619a55120d", addedAt: "2026-10-03T09:00:00Z"))
        let second = You.Passkey(key: PasskeyKey(credentialId: "ZZ01BBBBBBBBQ7Q7", publicKey: "pk",
                                                 aaguid: "bada5566-a7aa-401f-bd96-45619a55120d"))
        #expect(first.store == second.store)
        #expect(You.detail(first).hasPrefix("Id 7Q2F…K9F9 · added "))
        #expect(You.detail(second) == "Id ZZ01…Q7Q7")
        let phone = Directory.Device(id: "herder-ios", kind: .phone)
        let other = Directory.Device(id: "herder-ios-2", kind: .phone, lastSeen: now)
        #expect(YouSections.name(phone) == YouSections.name(other))
        #expect(YouSections.detail(phone) == "Id herder-ios")
        #expect(YouSections.detail(other).hasPrefix("Id herder-ios-2 · last seen "))
    }

    @Test func aHubLoginsPageSaysWhichHubItIs() throws {
        let logins = ProviderAccounts(machines: ProvidersFixture.tidyMachines(now: now), now: now).groups.flatMap(\.logins)
        let hub = try #require(logins.first { $0.title == "sam.security@example.com" && $0.hubLogin != nil })
        let own = try #require(logins.first { $0.title == "sam.security@example.com" && !$0.throughHub })
        #expect(AccountPage.scope(hub) == "Hub · all machines")
        #expect(AccountPage.scope(own) == nil)
    }
}
