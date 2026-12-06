import Foundation
import Herder
@testable import HerderKit
import Testing

/// What a removal asks first: the object by its identity, where it goes from, what is lost, and
/// a name to type where nothing brings it back across the fleet.
struct DestructiveConfirmationTests {
    private let now = Date(timeIntervalSince1970: 1_800_000_000)

    @Test func anObjectIsNamedWithItsLabelWhenTheLabelSaysMore() {
        #expect(DestructiveConfirmation.identity("sam@example.com", label: "Work") == "sam@example.com (Work)")
        #expect(DestructiveConfirmation.identity("sam@example.com", label: "SAM@example.com") == "sam@example.com")
        #expect(DestructiveConfirmation.identity("sam@example.com", label: nil) == "sam@example.com")
        #expect(DestructiveConfirmation.identity("sam@example.com", label: "") == "sam@example.com")
    }

    @Test func onlyWhatIsAskedForConfirms() {
        let asked = DestructiveConfirmation(title: "", scope: "", consequence: "", action: "", typed: "prod-key")
        #expect(!asked.confirms("prod"))
        #expect(asked.confirms("prod-key\n"))
        #expect(DestructiveConfirmation(title: "", scope: "", consequence: "", action: "").confirms(""))
    }

    @Test func theHubPageAsksTheSameAsTheProvidersList() {
        let login = ProviderLogin(name: "claude-sam.security@example.com.json", provider: "claude", label: "Sam Secutity",
                                  email: "sam.security@example.com", pin: "security", state: .active, until: nil,
                                  message: nil)
        let asked = HubPage.removal(of: login, hub: "home-hub")
        #expect(asked == .hubLogin("sam.security@example.com (Sam Secutity)", typed: "sam.security@example.com",
                                   provider: "Claude", hub: "home-hub"))
        #expect(asked.title == "Delete the hub login sam.security@example.com (Sam Secutity)?")
        #expect(asked.scope == "From the hub home-hub, so from every machine that uses it.")
    }

    @Test func aSecretsValueIsGoneForGoodSoItsNameIsTyped() {
        let secret = SecretInfo(set: "prod", name: "STRIPE_KEY", description: "", updatedAt: "2026-12-01T00:00:00Z")
        let asked = HubPage.Deleting.secret(secret).confirmation(hub: "home-hub")
        #expect(asked.title == "Delete the secret prod/STRIPE_KEY?")
        #expect(asked.scope == "From the hub home-hub, so from every host the set prod is granted to.")
        #expect(asked.consequence.hasPrefix("Its value is deleted for good."))
        #expect(asked.action == "Delete secret")
        #expect(asked.typed == "STRIPE_KEY")
        // An empty set loses no secret, so nothing is typed.
        #expect(HubPage.Deleting.set("prod").confirmation(hub: "home-hub").typed == nil)
    }

    @Test func aHubLoginsPageSaysWhichHubItIs() throws {
        let logins = ProviderAccounts(machines: ProvidersFixture.tidyMachines(now: now), now: now).groups.flatMap(\.logins)
        let hub = try #require(logins.first { $0.title == "sam.security@example.com" && $0.hubLogin != nil })
        let own = try #require(logins.first { $0.title == "sam.security@example.com" && !$0.throughHub })
        #expect(AccountPage.scope(hub) == "Hub · home-hub")
        #expect(AccountPage.scope(own) == nil)
    }
}
