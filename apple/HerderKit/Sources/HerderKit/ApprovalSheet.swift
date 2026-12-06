import Herder
import SwiftUI

/// Approving a new machine or a terminal sign-in: the question, the code to compare with the
/// terminal's, what approving does, then Approve with Face ID or Not Mine; once approved, what
/// comes next.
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
        VStack(alignment: .leading, spacing: Space.p20) {
            switch approval.state {
            case .approved: approved
            default: asking
            }
        }
        .padding(Space.p24)
        .frame(maxWidth: .infinity, alignment: .leading)
        .layer(.sheet)
        #if os(macOS)
        .frame(idealWidth: 420)
        #else
        .presentationDetents([.medium, .large])
        .presentationBackground(Theme.sheet)
        #endif
        .forcedColorScheme()
        .onChange(of: approval.state) { if approval.state == .declined { dismiss() } }
    }

    private var request: ApprovalRequest { approval.request }

    @ViewBuilder private var asking: some View {
        VStack(alignment: .leading, spacing: Space.p4) {
            Text(title).font(Theme.heading).foregroundStyle(Theme.text)
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityAddTraits(.isHeader)
            if !about.isEmpty {
                Text(about).font(Theme.meta).foregroundStyle(Theme.secondary)
            }
        }
        VStack(spacing: Space.p6) {
            Text(request.spokenCode)
                .font(.system(.largeTitle, design: .monospaced).weight(.semibold))
                .tracking(3)
                .foregroundStyle(Theme.text)
                .accessibilityIdentifier("approval-code")
            Text("Check that the terminal shows the same code")
                .font(Theme.meta).foregroundStyle(Theme.secondary)
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, Space.p16)
        .padding(.horizontal, Space.p12)
        .surface()
        VStack(alignment: .leading, spacing: Space.p12) {
            Text(consequence).font(Theme.body).foregroundStyle(Theme.text)
                .fixedSize(horizontal: false, vertical: true)
            KeyValueList(keyWidth: 88) {
                KeyValueRow("Fingerprint", request.shortFingerprint, mono: true)
            }
        }
        if case .failed(let why) = approval.state {
            Callout(.danger, title: "Couldn’t approve", message: why)
        }
        VStack(spacing: Space.p8) {
            Button { Task { await approval.approve() } } label: {
                Group {
                    if approval.state == .signing {
                        ProgressView().controlSize(.small).tint(Theme.onAccent)
                    } else {
                        Text("Approve with \(biometry)")
                    }
                }
                .frame(maxWidth: .infinity)
            }
            .buttonStyle(.primary)
            .disabled(approval.state == .signing)
            .keyboardShortcut(.defaultAction)
            .accessibilityIdentifier("approve")
            Button { approval.decline() } label: {
                Text(request.kind == .login ? "Not Me" : "Not Mine").frame(maxWidth: .infinity)
            }
            .buttonStyle(.secondary)
            .disabled(approval.state == .signing)
            .accessibilityIdentifier("decline")
        }
        .controlSize(.large)
        if offersNewPasskey, request.kind == .machine { newPasskey }
    }

    /// New to herder: your name, then a passkey made now. Anyone with a passkey uses it instead,
    /// or each of their devices would become a person of its own.
    @ViewBuilder private var newPasskey: some View {
        if naming {
            let name = newName.trimmingCharacters(in: .whitespacesAndNewlines)
            VStack(alignment: .leading, spacing: Space.p8) {
                FormField(label: "Your name") {
                    TextInput(placeholder: "Your name", text: $newName)
                        .accessibilityIdentifier("new-passkey-name")
                }
                Button { Task { await approval.approve(newPasskey: name) } } label: {
                    Text("Create Passkey as \(name.isEmpty ? "…" : name)").frame(maxWidth: .infinity)
                }
                .buttonStyle(.secondary)
                .controlSize(.large)
                .disabled(name.isEmpty || approval.state == .signing)
            }
        } else {
            Button("New to herder? Create a passkey") { naming = true }
                .buttonStyle(.ghost)
                .controlSize(.small)
                .frame(maxWidth: .infinity)
        }
    }

    @ViewBuilder private var approved: some View {
        VStack(spacing: Space.p8) {
            Image(systemName: "checkmark.circle.fill")
                .font(.largeTitle)
                .foregroundStyle(Theme.success)
                .accessibilityHidden(true)
            Text(doneTitle).font(Theme.heading).foregroundStyle(Theme.text)
                .multilineTextAlignment(.center)
                .accessibilityIdentifier("approved")
            Text(doneDetail).font(Theme.body).foregroundStyle(Theme.secondary)
                .multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true)
        }
        .frame(maxWidth: .infinity)
        .padding(.top, Space.p8)
        VStack(spacing: Space.p8) {
            Button {
                if request.kind == .machine { open() }
                dismiss()
            } label: {
                Text(request.kind == .login ? "Done" : "Open \(request.name)").frame(maxWidth: .infinity)
            }
            .buttonStyle(.primary)
            .keyboardShortcut(.defaultAction)
            if request.kind == .machine, !hubs.isEmpty {
                Button(action: linkHub) {
                    Text("Link a Hub for Backup and Secrets…").frame(maxWidth: .infinity)
                }
                .buttonStyle(.secondary)
            }
        }
        .controlSize(.large)
    }

    private var title: String {
        switch request.kind {
        case .machine: "Make \(request.name) yours?"
        case .login: "Sign in a terminal on \(request.name) as you?"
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
            teammates.isEmpty ? "You become its owner. Nobody else gets access unless you add them."
                : "You become its owner. \(Directory.list(teammates)) get\(teammates.count == 1 ? "s" : "") access only if you add them."
        case .login:
            "The terminal gets its own sign-in under your name, listed with your devices. Your passkey stays on this device."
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
        case .machine: "Your \(devices) can use it now, no code needed."
        case .login: "Sign it out from your devices in People."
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
