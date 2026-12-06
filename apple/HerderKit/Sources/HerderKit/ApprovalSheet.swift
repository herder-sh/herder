import Herder
import SwiftUI

/// Approving a new machine or a terminal sign-in: what asks, the large code to compare with the
/// terminal's, the fingerprint, then Approve with Face ID or Not mine; once approved, what comes
/// next.
// screen: approve
struct ApprovalSheet: View {
    let approval: Approval
    /// Your teammates' names, who get no access to a new machine until you add them.
    var teammates: [String] = []
    /// Your other devices, by kind: "Mac and iPhone".
    var devices = "Mac and iPhone"
    /// The hubs a new machine can back up to.
    var hubs: [String] = []
    var open: () -> Void = {}
    var linkHub: () -> Void = {}
    var biometry = Biometry.name
    /// Offers a new passkey, for someone new to herder: on a device with none of your machines.
    var offersNewPasskey = false
    @State private var newName = Fleet.deviceUserName
    @State private var naming = false
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            switch approval.state {
            case .approved: approved
            default: asking
            }
        }
        .padding(.horizontal, 18)
        .padding(.vertical, 20)
        .frame(maxWidth: .infinity, alignment: .leading)
        .layer(.sheet)
        #if os(macOS)
        .frame(idealWidth: 400)
        #else
        .presentationDetents([.medium, .large])
        .presentationBackground(Theme.sheet)
        #endif
        .preferredColorScheme(.dark)
        .onChange(of: approval.state) { if approval.state == .declined { dismiss() } }
    }

    private var request: ApprovalRequest { approval.request }

    @ViewBuilder private var asking: some View {
        Text(eyebrow).font(.caption).foregroundStyle(Theme.tertiary)
        Text(title).font(.title3.weight(.bold)).foregroundStyle(Theme.text)
            .fixedSize(horizontal: false, vertical: true)
            .padding(.top, 2)
        Text(about).font(Theme.body).foregroundStyle(Theme.secondary).padding(.top, 4)
        Text(request.spokenCode)
            .font(.system(size: 30, weight: .bold, design: .monospaced))
            .tracking(3.6)
            .foregroundStyle(Theme.text)
            .frame(maxWidth: .infinity)
            .padding(.top, 14)
            .accessibilityIdentifier("approval-code")
        Text("Check that the terminal shows the same code")
            .font(.caption).foregroundStyle(Theme.secondary)
            .frame(maxWidth: .infinity)
            .padding(.top, 4)
        VStack(alignment: .leading, spacing: 2) {
            Text("Fingerprint \(Text(request.shortFingerprint).font(Theme.monoSmall).foregroundStyle(Theme.secondary))")
            Text(consequence).fixedSize(horizontal: false, vertical: true)
        }
        .font(.footnote)
        .foregroundStyle(Theme.text)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.vertical, 10)
        .padding(.horizontal, 12)
        .background(.card, in: .rect(cornerRadius: Radius.lg))
        .padding(.vertical, 12)
        if case .failed(let why) = approval.state {
            Text(why).font(.footnote).foregroundStyle(Theme.danger).padding(.bottom, 8)
        }
        WideButton(title: "Approve with \(biometry)", primary: true) { Task { await approval.approve() } }
            .disabled(approval.state == .signing)
            .keyboardShortcut(.defaultAction)
            .accessibilityIdentifier("approve")
        WideButton(title: request.kind == .login ? "Not me" : "Not mine", danger: true) {
            approval.decline()
        }
        .padding(.top, 8)
        .accessibilityIdentifier("decline")
        if offersNewPasskey, request.kind == .machine { newPasskey }
    }

    /// New to herder: your name, then a passkey made now. Anyone with a passkey uses it instead,
    /// or each of their devices would become a person of its own.
    @ViewBuilder private var newPasskey: some View {
        if naming {
            TextField("Your name", text: $newName)
                .textFieldStyle(.roundedBorder)
                .padding(.top, 14)
                .accessibilityIdentifier("new-passkey-name")
            let name = newName.trimmingCharacters(in: .whitespacesAndNewlines)
            WideButton(title: "Create Passkey as \(name.isEmpty ? "…" : name)") {
                Task { await approval.approve(newPasskey: name) }
            }
            .disabled(name.isEmpty || approval.state == .signing)
            .padding(.top, 8)
        } else {
            Button("New to herder? Create a passkey") { naming = true }
                .font(.footnote)
                .buttonStyle(.plain)
                .foregroundStyle(Theme.secondary)
                .frame(maxWidth: .infinity)
                .padding(.top, 14)
        }
    }

    @ViewBuilder private var approved: some View {
        Image(systemName: "face.smiling")
            .font(.system(size: 26))
            .foregroundStyle(Theme.accent)
            .frame(width: 58, height: 58)
            .overlay(RoundedRectangle(cornerRadius: 16).strokeBorder(Theme.accent, lineWidth: 2.5))
            .frame(maxWidth: .infinity)
            .padding(.top, 4)
            .padding(.bottom, 10)
        Text(doneTitle).font(.title3.weight(.bold)).foregroundStyle(Theme.text)
            .multilineTextAlignment(.center)
            .frame(maxWidth: .infinity)
            .accessibilityIdentifier("approved")
        Text(doneDetail).font(Theme.body).foregroundStyle(Theme.secondary)
            .multilineTextAlignment(.center)
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity)
            .padding(.top, 4)
            .padding(.bottom, 12)
        if request.kind == .machine, !hubs.isEmpty {
            Button(action: linkHub) {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Next: \(Text("Link a hub").bold()) for backup and secrets").foregroundStyle(Theme.text)
                    Text(hubs.joined(separator: " · ")).foregroundStyle(Theme.secondary)
                }
                .font(.footnote)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.vertical, 10)
                .padding(.horizontal, 12)
                .background(.card, in: .rect(cornerRadius: Radius.lg))
                .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .padding(.bottom, 12)
        }
        WideButton(title: request.kind == .login ? "Done" : "Open \(request.name)", primary: true) {
            if request.kind == .machine { open() }
            dismiss()
        }
        .keyboardShortcut(.defaultAction)
    }

    private var eyebrow: String {
        switch request.kind {
        case .machine: "NEW MACHINE"
        case .login: "TERMINAL SIGN-IN"
        }
    }

    private var title: String {
        switch request.kind {
        case .machine: "\(request.name) wants you as its owner"
        case .login: "A terminal on \(request.name) wants to sign in as you"
        }
    }

    private var about: String {
        switch request.kind {
        case .machine: request.about
        case .login: (["herder login"] + [request.about].filter { !$0.isEmpty }).joined(separator: " · ")
        }
    }

    private var consequence: String {
        switch request.kind {
        case .machine:
            teammates.isEmpty ? "It becomes yours; nobody else gets access unless you add them."
                : "It becomes yours; \(Directory.list(teammates)) get\(teammates.count == 1 ? "s" : "") access only if you add them."
        case .login:
            "It gets its own sign-in under you, listed with your devices. Your passkey stays on this device."
        }
    }

    private var doneTitle: String {
        switch request.kind {
        case .machine: "\(request.name) is yours"
        case .login: "The terminal on \(request.name) is signed in"
        }
    }

    private var doneDetail: String {
        switch request.kind {
        case .machine: "Your \(devices) can use it now: no code needed on them."
        case .login: "It's listed under your devices in People; sign it out there."
        }
    }
}

/// The approval a `herder://own` or `herder://login` link opens, signed with this device's
/// passkey and sent to the machine.
// screen: approve-link
struct ApproveSheet: View {
    let fleet: Fleet
    @State private var approval: Approval
    let open: (HostId) -> Void
    let linkHub: () -> Void

    init(fleet: Fleet, request: ApprovalRequest, open: @escaping (HostId) -> Void, linkHub: @escaping () -> Void) {
        self.fleet = fleet
        self.open = open
        self.linkHub = linkHub
        _approval = State(initialValue: Approval(request, authenticator: passkeyAuthenticator()) {
            try await fleet.approve(request, with: $0, newPasskey: $1)
        })
    }

    var body: some View {
        ApprovalSheet(approval: approval,
                      hubs: fleet.machines.filter { !$0.hosts.isEmpty }.map(\.name),
                      open: { if let machine = approval.machine { open(machine) } },
                      linkHub: linkHub,
                      offersNewPasskey: fleet.machines.isEmpty)
            // A hub setup waiting on it fails once it closes unapproved; approved, it went on.
            .onDisappear { fleet.settleClaim(approval.request, .failure(CancellationError())) }
    }
}
