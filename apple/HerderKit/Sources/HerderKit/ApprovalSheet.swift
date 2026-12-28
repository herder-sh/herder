import Herder
import SwiftUI

/// Approving a new machine, or a terminal's or a browser's sign-in, as a Mac sheet: the question with what
/// approving does under it, the code to compare with the terminal's and the machine's facts as
/// a group, then Not mine and Approve with Face ID; once approved, what comes next.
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
    var now = Date.now
    @State private var newName = Fleet.deviceUserName
    @State private var naming = false
    @Environment(\.dismiss) private var dismiss
    @Environment(\.touchLayout) private var touch

    var body: some View {
        VStack(alignment: .leading, spacing: Space.p16) {
            switch approval.state {
            case .approved: approved
            default: asking
            }
        }
        .padding(Space.p20)
        .frame(maxWidth: .infinity, alignment: .leading)
        .layer(.sheet)
        #if os(macOS)
        .frame(minWidth: 320, idealWidth: 460, maxWidth: 460)
        .fixedSize(horizontal: false, vertical: true)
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
            Text(title.unbroken).font(Theme.heading).foregroundStyle(Theme.text)
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityLabel(title)
                .accessibilityAddTraits(.isHeader)
            Text(consequence).font(Theme.body).foregroundStyle(Theme.secondary)
                .fixedSize(horizontal: false, vertical: true)
        }
        VStack(spacing: 0) {
            fact("Code") {
                Text(request.spokenCode)
                    .font(.system(.title3, design: .monospaced).weight(.semibold))
                    .tracking(2)
                    .foregroundStyle(Theme.text)
                    .accessibilityIdentifier("approval-code")
            }
            ForEach(request.facts(now: now), id: \.name) { item in
                RowDivider()
                fact(item.name) {
                    Text(verbatim: item.value).font(Theme.body).foregroundStyle(Theme.secondary)
                        .lineLimit(3).truncationMode(.middle)
                        .multilineTextAlignment(touch ? .leading : .trailing)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            if !request.fingerprint.isEmpty {
                RowDivider()
                fact("Fingerprint") {
                    Text(request.shortFingerprint).font(Theme.mono).foregroundStyle(Theme.secondary)
                }
            }
        }
        .surface()
        if let untold = request.untold {
            Callout(.warning, title: "Details not available", message: untold)
        }
        Text(advice)
            .font(Theme.meta).foregroundStyle(Theme.secondary)
            .fixedSize(horizontal: false, vertical: true)
            .accessibilityIdentifier("approval-advice")
        if case .failed(let why) = approval.state {
            Callout(.danger, title: "Couldn’t approve", message: why)
        }
        buttons {
            Button { approval.decline() } label: {
                Text(request.kind == .machine ? "Not mine" : "Not me").frame(maxWidth: touch ? .infinity : nil)
            }
            .buttonStyle(.secondary)
            .disabled(approval.state == .signing)
            .accessibilityIdentifier("decline")
        } primary: {
            Button { Task { await approval.approve() } } label: {
                Group {
                    if approval.state == .signing {
                        ProgressView().controlSize(.small).tint(Theme.onAccent)
                    } else {
                        Text("Approve with \(biometry)")
                    }
                }
                .frame(maxWidth: touch ? .infinity : nil)
            }
            .buttonStyle(.primary)
            .disabled(approval.state == .signing)
            .keyboardShortcut(.defaultAction)
            .accessibilityIdentifier("approve")
        }
        if offersNewPasskey, request.kind == .machine { newPasskey }
    }

    /// A fact of the request: its name on the left, its value on the right, as a group's row.
    /// One fact: key and value on a line on the Mac; on a touch screen the key goes above its
    /// value, which then has the whole width.
    @ViewBuilder private func fact<Value: View>(_ key: String, @ViewBuilder value: () -> Value) -> some View {
        if touch {
            VStack(alignment: .leading, spacing: Space.p2) {
                Text(key).font(Theme.meta).foregroundStyle(Theme.secondary).lineLimit(1)
                value()
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, Theme.cellPadding)
            .padding(.vertical, Space.p8)
        } else {
            HStack(spacing: Space.p12) {
                Text(key).font(Theme.body).foregroundStyle(Theme.text)
                Spacer(minLength: Space.p8)
                value()
            }
            .padding(.horizontal, Theme.cellPadding)
            .frame(minHeight: Theme.rowHeight)
        }
    }

    /// A sheet's buttons: right-aligned push buttons on the Mac, the primary last; stacked and
    /// full width on a touch screen, the primary first.
    @ViewBuilder private func buttons(@ViewBuilder secondary: () -> some View,
                                      @ViewBuilder primary: () -> some View) -> some View {
        if touch {
            VStack(spacing: Space.p8) {
                primary()
                secondary()
            }
            .controlSize(.large)
        } else {
            HStack(spacing: Space.p8) {
                Spacer()
                secondary()
                primary()
            }
            .padding(.top, Space.p4)
        }
    }

    /// New to herder: your name, then a passkey made now. Anyone with a passkey uses it instead,
    /// or each of their devices would become a person of its own.
    @ViewBuilder private var newPasskey: some View {
        if naming {
            let name = newName.trimmingCharacters(in: .whitespacesAndNewlines)
            FormField(label: "Your name") {
                TextInput(placeholder: "Your name", text: $newName)
                    .accessibilityIdentifier("new-passkey-name")
            }
            HStack {
                Spacer(minLength: 0)
                Button("Create passkey as \(name.isEmpty ? "…" : name)") {
                    Task { await approval.approve(newPasskey: name) }
                }
                .buttonStyle(.secondary)
                .disabled(name.isEmpty || approval.state == .signing)
            }
        } else {
            Button("New to herder? Create a passkey…") { naming = true }
                .buttonStyle(.ghost)
                .controlSize(.small)
        }
    }

    @ViewBuilder private var approved: some View {
        HStack(alignment: .top, spacing: Space.p12) {
            Image(systemName: "checkmark.circle.fill")
                .font(.title2)
                .foregroundStyle(Theme.success)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: Space.p4) {
                Text(doneTitle.unbroken).font(Theme.heading).foregroundStyle(Theme.text)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityLabel(doneTitle)
                    .accessibilityIdentifier("approved")
                Text(doneDetail).font(Theme.body).foregroundStyle(Theme.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        buttons {
            if request.kind == .machine, !hubs.isEmpty {
                Button(action: linkHub) {
                    Text("Link a hub…").frame(maxWidth: touch ? .infinity : nil)
                }
                .buttonStyle(.secondary)
                .help("Backs the machine up to a hub and gives it the hub’s secrets")
            }
        } primary: {
            Button {
                if request.kind == .machine { open() }
                dismiss()
            } label: {
                Text(request.kind == .machine ? "Open \(request.name)" : "Done")
                    .lineLimit(1).truncationMode(.middle)
                    .frame(maxWidth: touch ? .infinity : nil)
            }
            .buttonStyle(.primary)
            .keyboardShortcut(.defaultAction)
        }
    }

    private var title: String {
        switch request.kind {
        case .machine: "Make \(request.name) yours?"
        case .login where request.thisComputer != nil: "A sign-in through herder on this computer"
        case .login: "Sign in a terminal on \(request.name) as you?"
        case .browser: "Sign in a browser on \(request.name) as you?"
        }
    }

    private var advice: String {
        let started = " Approve only a login you started just now."
        return switch request.kind {
        case .machine: "Check that the terminal shows the same code."
        case .login where request.thisComputer != nil: "Check that the browser shows \(request.spokenCode)." + started
        case .login: "Check that the terminal shows the same code." + started
        case .browser: "Check that the browser shows the same code." + started
        }
    }

    private var consequence: String {
        switch request.kind {
        case .machine:
            teammates.isEmpty ? "You become its owner. Nobody else gets access unless you add them."
                : "You become its owner. \(Directory.list(teammates)) get\(teammates.count == 1 ? "s" : "") access only if you add them."
        case .login where request.thisComputer != nil:
            "The browser gets its own sign-in to \(request.name) under your name, listed with your devices. Your passkey stays on this device."
        case .login:
            "The terminal gets its own sign-in under your name, listed with your devices. Your passkey stays on this device."
        case .browser:
            "The browser can use herder on \(request.name) as you for 30 days. Your passkey stays on this device."
        }
    }

    private var doneTitle: String {
        switch request.kind {
        case .machine: "\(request.name) is yours"
        case .login where request.thisComputer != nil: "The browser on this computer is signed in to \(request.name)"
        case .login: "The terminal on \(request.name) is signed in"
        case .browser: "The browser is signed in to \(request.name)"
        }
    }

    private var doneDetail: String {
        switch request.kind {
        case .machine:
            hubs.isEmpty ? "Your \(devices) can use it now, no code needed."
                : "Your \(devices) can use it now, no code needed. Link a hub to back it up and give it the hub’s secrets."
        case .login: "Sign it out from your devices in People."
        case .browser: "It stays signed in for 30 days, or until it signs out."
        }
    }
}

/// The approval a `herder://own` or `herder://login` link opens, signed with this device's
/// passkey and sent to the machine. A login is looked up on its machine first, so the approval
/// says which device waits; one that cannot be looked up is not offered.
// screen: approve-link
struct ApproveSheet: View {
    let fleet: Fleet
    let request: ApprovalRequest
    @State private var approval: Approval?
    @State private var problem = ""
    @Environment(\.dismiss) private var dismiss
    let open: (HostId) -> Void
    let linkHub: () -> Void

    init(fleet: Fleet, request: ApprovalRequest, open: @escaping (HostId) -> Void, linkHub: @escaping () -> Void) {
        self.fleet = fleet
        self.request = request
        self.open = open
        self.linkHub = linkHub
        _approval = State(initialValue: request.kind == .login ? nil : Self.approval(of: request, on: fleet))
    }

    var body: some View {
        if let approval {
            ApprovalSheet(approval: approval,
                          hubs: fleet.machines.filter { !$0.hosts.isEmpty }.map(\.name),
                          open: { if let machine = approval.machine { open(machine) } },
                          linkHub: linkHub,
                          offersNewPasskey: fleet.machines.isEmpty)
                // A hub setup waiting on it fails once it closes unapproved; approved, it went on.
                .onDisappear { fleet.settleClaim(request, .failure(CancellationError())) }
        } else {
            LoginLookup(name: request.name, problem: problem) { dismiss() }
                .task {
                    do {
                        approval = Self.approval(of: try await fleet.lookedUp(request), on: fleet)
                    } catch {
                        problem = describe(error)
                    }
                }
        }
    }

    private static func approval(of request: ApprovalRequest, on fleet: Fleet) -> Approval {
        Approval(request, authenticator: passkeyAuthenticator()) {
            try await fleet.approve(request, with: $0, newPasskey: $1)
        }
    }
}

/// While a login is looked up on its machine, and why it cannot be approved when it is not
/// found.
struct LoginLookup: View {
    let name: String
    var problem = ""
    let close: () -> Void

    var body: some View {
        SheetScaffold(title: "Approve a sign-in", subtitle: "On \(name).", height: 240) {
            if problem.isEmpty {
                HStack(spacing: Space.p8) {
                    ProgressView().controlSize(.small)
                    Text("Looking up which device waits…").font(Theme.body).foregroundStyle(Theme.secondary)
                }
            } else {
                Callout(.danger, title: "Nothing to approve", message: problem)
                    .accessibilityIdentifier("login-lookup-failed")
            }
        } footer: {
            Spacer()
            Button("Close", action: close).buttonStyle(.secondary)
        }
    }
}
