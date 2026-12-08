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
