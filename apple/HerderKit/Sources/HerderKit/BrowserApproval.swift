import Herder
import SwiftUI

/// Approving a browser's sign-in to a hub's web hostname. The code it shows, typed here or
/// carried by its page's `herder://browser` link, is looked up on your hubs; then the approval
/// sheet names the browser and the hostname, and Face ID approves.
// screen: approve-browser
struct BrowserApproveSheet: View {
    let fleet: Fleet
    /// The code and hostname of a `herder://browser` link, looked up at once.
    var link: ApprovalRequest?
    @State private var code = ""
    @State private var problem = ""
    @State private var approval: Approval?

    var body: some View {
        if let approval {
            ApprovalSheet(approval: approval)
        } else {
            SheetScaffold(title: "Approve a Browser", subtitle: "Enter the code the browser shows.", height: 300) {
                FormField(label: "Code", error: problem) {
                    TextInput(placeholder: "MNPA-QRRW", text: $code, mono: true)
                        .accessibilityIdentifier("browser-code")
                }
            } footer: {
                Spacer()
                ActionButton(title: "Continue", style: .primary) { await lookUp() }
                    .frame(maxWidth: 160)
                    .disabled(code.trimmingCharacters(in: .whitespaces).isEmpty)
                    .keyboardShortcut(.defaultAction)
                    .accessibilityIdentifier("browser-continue")
            }
            .task {
                guard let link, code.isEmpty else { return }
                code = link.code
                await lookUp()
            }
        }
    }

    private func lookUp() async {
        problem = ""
        do {
            let request = try await fleet.browserRequest(code: code.trimmingCharacters(in: .whitespaces),
                                                         hostname: link?.name)
            approval = Approval(request, authenticator: passkeyAuthenticator()) {
                try await fleet.approve(request, with: $0, newPasskey: $1)
            }
        } catch {
            problem = describe(error)
        }
    }
}

/// A browser signed in to one of your hubs, as You lists it.
struct YouBrowser: Identifiable, Equatable {
    /// The hub it is signed in to, and that hub's name.
    let hostId: HostId
    let hub: String
    let session: BrowserSession
    /// Whose it is, when not yours: an owner sees everyone's.
    var person: String?

    var id: String { "\(hostId)/\(session.sessionId)" }
    var signedIn: Date? { Timestamp.date(session.createdAt) }
}

extension Fleet {
    /// The browsers signed in to your connected hubs, oldest first. Machines that serve no web
    /// hostname are passed over.
    func browserSessions(me: PersonId?, people: [HostId: [PersonInfo]]) async -> [YouBrowser] {
        var browsers: [YouBrowser] = []
        for machine in machines where machine.connection == .connected {
            guard case .browserSessions(let sessions)? = try? await client.send(hostId: machine.hostId,
                                                                               command: .listBrowserSessions)
            else { continue }
            for session in sessions {
                let person = session.personId == me ? nil
                    : people[machine.hostId]?.first { $0.personId == session.personId }?.name
                browsers.append(YouBrowser(hostId: machine.hostId, hub: machine.name, session: session, person: person))
            }
        }
        return browsers.sorted { $0.session.createdAt < $1.session.createdAt }
    }

    /// Signs `browser` out of its hub: its cookie stops working at once.
    func signOut(_ browser: YouBrowser) async throws {
        _ = try await client.send(hostId: browser.hostId,
                                  command: .revokeBrowserSession(sessionId: browser.session.sessionId))
    }
}
