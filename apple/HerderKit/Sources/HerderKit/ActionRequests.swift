import Foundation
import Herder
import Observation
import SwiftUI

/// What one of your devices without a passkey, a TUI signed in with `herder login`, asks a
/// machine to do that needs your Face ID: open or attach to a terminal, change a secret. The
/// machine holds it until you approve or refuse it here, or it expires.
struct ActionRequest: Identifiable, Equatable {
    let hostId: HostId
    /// The machine it asks, by name.
    let machine: String
    let request: Herder.ApprovalRequest

    var id: String { "\(hostId)/\(request.requestId)" }

    /// "Open a terminal on trash-can-01?"
    var title: String { "\(request.action) on \(machine)?" }

    /// "From the TUI · herder 0.17.0": the device asking, by its client.
    var from: String { "From \(asker)" }

    /// "the TUI · herder 0.17.0": the device asking, by its client.
    var asker: String {
        let version = request.client.split(separator: "/", maxSplits: 1).dropFirst().map { "herder \($0)" }
        return ([device] + version).joined(separator: " · ")
    }

    /// "the TUI": the device asking, without its version.
    var device: String {
        let client = request.client.split(separator: "/", maxSplits: 1).first.map(String.init) ?? request.client
        return switch client {
        case "herder-tui": "the TUI"
        case "herder-cli": "the herder CLI"
        default: client
        }
    }

    var expires: Date? { Timestamp.date(request.expiresAt) }
}

extension Fleet {
    /// What your devices without a passkey ask of every machine, oldest first.
    var actionRequests: [ActionRequest] { Self.actionRequests(machines) }

    nonisolated static func actionRequests(_ machines: [Machine]) -> [ActionRequest] {
        machines
            .flatMap { machine in machine.approvals.map { ActionRequest(hostId: machine.hostId, machine: machine.name, request: $0) } }
            .sorted { $0.request.expiresAt < $1.request.expiresAt }
    }
}

/// Settling a request: Face ID signs the approval, and the machine lets the device that asked do
/// that one thing; Refuse tells it no. The sheet closes once the machine closes the request.
@MainActor @Observable
final class ActionApproval {
    enum State: Equatable {
        case asking
        case signing
        case settled
        case failed(String)
    }

    /// Approves the request (true), signing with Face ID, or refuses it (false).
    typealias Settle = @MainActor (Bool) async throws -> Void

    let request: ActionRequest
    private(set) var state = State.asking
    private let settle: Settle

    init(_ request: ActionRequest, settle: @escaping Settle) {
        self.request = request
        self.settle = settle
    }

    func approve() async { await run(true) }

    func refuse() async { await run(false) }

    private func run(_ approve: Bool) async {
        state = .signing
        do {
            try await settle(approve)
            state = .settled
        } catch {
            // Closing the Face ID prompt is no failure: the request waits to be approved again.
            // It comes back through the client core as FaceID's "Face ID was cancelled".
            let why = describe(error)
            state = isCancelled(error) || why.hasSuffix(" was cancelled") ? .asking : .failed(why)
        }
    }
}

/// A request of a device without a passkey: what it asks to do on which machine, who asks, and
/// how long it waits; then Approve with Face ID or Refuse.
// screen: action-request
struct ActionRequestSheet: View {
    let approval: ActionApproval
    var biometry = Biometry.name
    /// When the expiry is counted from; the live sheet counts from now.
    var now: Date?

    @Environment(\.touchLayout) private var touch

    private var request: ActionRequest { approval.request }

    var body: some View {
        VStack(alignment: .leading, spacing: Space.p16) {
            VStack(alignment: .leading, spacing: Space.p4) {
                Text(request.title.unbroken).font(Theme.heading).foregroundStyle(Theme.text)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityLabel(request.title)
                    .accessibilityAddTraits(.isHeader)
                    .accessibilityIdentifier("action-request-title")
                Text("Approving lets \(request.device) do this once, and nothing else.")
                    .font(Theme.body).foregroundStyle(Theme.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            VStack(spacing: 0) {
                fact("Asked by") {
                    Text(request.asker).font(Theme.body).foregroundStyle(Theme.secondary).lineLimit(1)
                }
                if request.expires != nil {
                    RowDivider()
                    fact("Expires") { expiry.font(Theme.body.monospacedDigit()).foregroundStyle(Theme.secondary) }
                }
            }
            .surface()
            if case .failed(let why) = approval.state {
                Callout(.danger, title: "Couldn’t send your answer", message: why)
            }
            buttons
                .disabled(approval.state == .signing || approval.state == .settled)
        }
        .padding(Space.p20)
        .frame(maxWidth: .infinity, alignment: .leading)
        .layer(.sheet)
        #if os(macOS)
        .frame(minWidth: 320, idealWidth: 460, maxWidth: 460)
        .fixedSize(horizontal: false, vertical: true)
        #else
        .presentationDetents([.medium])
        .presentationBackground(Theme.sheet)
        #endif
        .forcedColorScheme()
    }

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

    /// Refuse and Approve: right-aligned push buttons on the Mac, Approve last; stacked and full
    /// width on a touch screen, Approve first.
    @ViewBuilder private var buttons: some View {
        let refuse = Button { Task { await approval.refuse() } } label: {
            Text("Refuse").frame(maxWidth: touch ? .infinity : nil)
        }
        .buttonStyle(.secondary)
        .accessibilityIdentifier("refuse-action")
        let approve = Button { Task { await approval.approve() } } label: {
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
        .keyboardShortcut(.defaultAction)
        .accessibilityIdentifier("approve-action")
        if touch {
            VStack(spacing: Space.p8) { approve; refuse }.controlSize(.large)
        } else {
            HStack(spacing: Space.p8) { Spacer(); refuse; approve }.padding(.top, Space.p4)
        }
    }

    /// "in 1:52": how long the request still waits.
    @ViewBuilder private var expiry: some View {
        if let expires = request.expires {
            if let now {
                Text("in \(Duration.seconds(max(0, expires.timeIntervalSince(now))).formatted(.time(pattern: .minuteSecond)))")
            } else {
                Text("in \(Text(timerInterval: Date.now...max(expires, .now), countsDown: true))")
            }
        }
    }
}

/// The request a machine holds for one of your devices without a passkey, settled through the
/// client core: approving asks Face ID for the assertion.
struct ActionRequestPresenter: View {
    let fleet: Fleet
    @State private var approval: ActionApproval

    init(fleet: Fleet, request: ActionRequest) {
        self.fleet = fleet
        _approval = State(initialValue: ActionApproval(request) { approve in
            if approve {
                try await fleet.client.approveAction(hostId: request.hostId, requestId: request.request.requestId)
            } else {
                try await fleet.client.refuseAction(hostId: request.hostId, requestId: request.request.requestId)
            }
        })
    }

    var body: some View {
        ActionRequestSheet(approval: approval)
    }
}
