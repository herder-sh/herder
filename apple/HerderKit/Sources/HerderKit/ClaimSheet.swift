import SwiftUI

/// Claim your machines: what becomes yours, then Create passkey and claim, then the users that
/// need a decision. Closing it puts it off until the next launch.
// screen: claim
struct ClaimSheet: View {
    @State private var claim: Claim
    /// Where the machines' versions come from as they update.
    private let fleet: Fleet?

    init(claim: Claim, fleet: Fleet? = nil) {
        _claim = State(initialValue: claim)
        self.fleet = fleet
    }

    /// Claims `plan` on `fleet`'s machines with your passkey; a machine too old updates first.
    init(fleet: Fleet, plan: ClaimPlan) {
        let client = fleet.client
        self.init(claim: Claim(plan, authenticator: passkeyAuthenticator(),
                               send: { try await client.send(hostId: $0, command: $1) },
                               update: { fleet.updateHerder(on: $0, when: .idle) },
                               reconnect: { hostId in
                                   // Its hello then names you; one that does not answer reconnects later.
                                   _ = try? await client.reconnect(hostId: hostId)
                                   fleet.update(client.machines())
                               }),
                  fleet: fleet)
    }

    static let title = "Claim your machines"

    var body: some View {
        SheetScaffold(title: Self.title, subtitle: claim.plan.headline, height: 620, hint: claim.plan.detail) {
            ClaimContent(claim: claim)
        } footer: {
            ClaimButtons(claim: claim)
        }
        #if os(iOS)
        .presentationDetents([.large])
        #endif
        .onChange(of: fleet?.machines.map(\.herderVersion), initial: true) {
            if let fleet { claim.refresh(fleet.machines) }
        }
    }

    /// The line under a machine's name: what changes, what it needs, or why it refused.
    static func line(_ machine: ClaimPlan.Machine, _ row: Claim.Row) -> String {
        switch row {
        case .outdated(updating: false): "Needs herder \(ClaimPlan.short(ClaimPlan.needs))\(machine.version.map { " · runs \($0)" } ?? "")"
        case .outdated(updating: true): "Updating; claimable once it restarts"
        case .failed(let reason): reason
        case .ready, .claiming, .claimed: machine.change
        }
    }
}

/// The claim's one forward step: claim, update, apply the decisions, or Done.
struct ClaimButtons: View {
    let claim: Claim
    @State private var removal: DestructiveAction?
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        Spacer()
        Group {
            if claim.claimable {
                primary(claim.plan.known.isEmpty ? "Create Passkey and Claim" : "Claim with Passkey") {
                    Task { await claim.claim() }
                }
                .disabled(claim.working || claim.name.trimmingCharacters(in: .whitespaces).isEmpty)
                .accessibilityIdentifier("claim")
            } else if !claim.outdated.isEmpty {
                primary("Update All") { claim.updateAll() }
                    .accessibilityIdentifier("update-all")
            } else if claim.claimed && !claim.done {
                primary("Apply Decisions") { decide() }
                    .disabled(claim.working)
                    .accessibilityIdentifier("decide")
            } else if claim.done {
                primary("Done") { dismiss() }
            }
        }
        .destructiveConfirmation($removal)
    }

    private func primary(_ title: String, action: @escaping () -> Void) -> some View {
        Button(action: action) { Text(title).frame(maxWidth: .infinity) }
            .buttonStyle(.primary)
            .controlSize(.large)
            .fixedSize()
            .keyboardShortcut(.defaultAction)
    }

    /// Applies the answers, asking first when one removes someone.
    private func decide() {
        let removed = claim.questions.filter { claim.answers[$0.id] == .remove }
        guard !removed.isEmpty else {
            Task { await claim.decide() }
            return
        }
        let machines = removed.map(\.machine).reduce(into: [String]()) { if !$0.contains($1) { $0.append($1) } }
        removal = DestructiveAction(
            verb: "Remove", object: removed.count == 1 ? "user" : "users",
            identity: Directory.list(removed.map(\.user)),
            scope: .machine(Directory.list(machines)),
            consequences: ["Their devices are signed out there, and they can no longer use it."],
            recovery: "Invite them again from People.") {
            await claim.decide()
            return nil
        }
    }
}

/// What becomes yours, and the users that need a decision; your name first when no machine
/// knows it.
struct ClaimContent: View {
    @Bindable var claim: Claim

    var body: some View {
        if claim.plan.known.isEmpty && claim.plan.name.isEmpty {
            FormField(label: "Your name", help: "What your passkey is saved under.") {
                TextInput(placeholder: "Tomas", text: $claim.name)
                    .accessibilityIdentifier("claimName")
            }
        }
        VStack(alignment: .leading, spacing: Space.p8) {
            SectionHeader("Becomes yours", count: claim.machines.count)
            SettingsGroup {
                ForEach(Array(claim.machines.enumerated()), id: \.element.id) { index, machine in
                    if index > 0 { RowDivider() }
                    machineRow(machine)
                }
            }
        }
        if !claim.questions.isEmpty {
            VStack(alignment: .leading, spacing: Space.p8) {
                SectionHeader("Needs a decision", count: claim.questions.count)
                SettingsGroup {
                    ForEach(Array(claim.questions.enumerated()), id: \.element.id) { index, question in
                        if index > 0 { RowDivider() }
                        questionRow(question)
                    }
                }
            }
        }
    }

    private func machineRow(_ machine: ClaimPlan.Machine) -> some View {
        let row = claim.rows[machine.id] ?? .ready
        return HStack(spacing: Space.p12) {
            VStack(alignment: .leading, spacing: Space.p2) {
                Text(machine.name).font(Theme.label).foregroundStyle(Theme.text)
                Text(ClaimSheet.line(machine, row)).font(Theme.meta)
                    .foregroundStyle(row.failed ? Theme.danger : row == .outdated(updating: false) ? Theme.attention : Theme.secondary)
                    .lineLimit(1)
            }
            Spacer(minLength: Space.p8)
            switch row {
            case .outdated(let updating):
                if machine.version == nil {
                    CopyPill(title: "herder update", text: "herder update")
                        .help("Run it on \(machine.name) to update herder there")
                } else {
                    Button(updating ? "Updating…" : "Update", systemImage: "arrow.up.circle") {
                        claim.update(machine.id)
                    }
                    .buttonStyle(.secondary)
                    .controlSize(.small)
                    .disabled(updating)
                    .accessibilityIdentifier("update-\(machine.name)")
                }
            case .ready: EmptyView()
            case .claiming: ProgressView().controlSize(.small)
            case .claimed: Badge("Yours", symbol: "checkmark", tone: .success)
            case .failed: Badge("Failed", symbol: "xmark", tone: .danger)
            }
        }
        .padding(.horizontal, Theme.cellPadding)
        .padding(.vertical, Space.p12)
    }

    private func questionRow(_ question: ClaimPlan.Question) -> some View {
        HStack(spacing: Space.p12) {
            VStack(alignment: .leading, spacing: Space.p2) {
                Text("“\(question.user)” on \(question.machine)").font(Theme.label).foregroundStyle(Theme.text)
                if let refusal = claim.refusals[question.id] {
                    Text(refusal).font(Theme.meta).foregroundStyle(Theme.danger).lineLimit(1)
                } else {
                    Text(question.reason).font(Theme.meta).foregroundStyle(Theme.secondary)
                }
            }
            Spacer(minLength: Space.p8)
            ValueMenu(title: "Who is \(question.user) on \(question.machine)",
                      selection: Binding(get: { claim.answers[question.id] ?? .me }, set: { claim.answers[question.id] = $0 }),
                      label: (claim.answers[question.id] ?? .me).title) {
                ForEach(ClaimPlan.Answer.allCases, id: \.self) { Text($0.title).tag($0) }
            }
            .controlSize(.small)
        }
        .padding(.horizontal, Theme.cellPadding)
        .padding(.vertical, Space.p12)
    }
}
