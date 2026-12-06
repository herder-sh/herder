import Herder
import SwiftUI

/// Where other devices reach a machine from outside its networks: the public addresses its
/// owner sets here once. They are the machine's setting, so it names them in every hello, invite
/// and claim link, and every device of every person on it dials them with nothing to type.
// screen: public-addresses
struct PublicAddressesSection: View {
    let fleet: Fleet
    let machine: Machine
    /// The addresses as the machine said last; `nil` until it did.
    @State var addresses: [String]?
    @State private var newAddress = ""
    @State private var error: String?
    @State private var removal: DestructiveAction?
    /// Bumped to read the addresses again after a failed read.
    @State private var reads = 0

    static let caption = "A port forward or TCP proxy to port 7447, or a VPN address, as host:port; or a tunnel that unwraps HTTPS, such as a Cloudflare Tunnel, as its https:// address. Every device picks these up when it next connects."

    var body: some View {
        SettingsList(title: "Public addresses", caption: Self.caption) {
            if let addresses {
                if addresses.isEmpty {
                    EmptyRow(text: "None yet: reached only on its own networks, or through a hub")
                }
                ForEach(Array(addresses.enumerated()), id: \.element) { index, address in
                    if index > 0 { RowDivider() }
                    DataRow(title: address, titleTruncation: .middle) {
                        EmptyView()
                    } menu: {
                        Button("Remove from \(machine.name)…", systemImage: "trash", role: .destructive) {
                            remove(address, from: addresses)
                        }
                        .accessibilityIdentifier("public-address-remove")
                    }
                }
                RowDivider()
                HStack(spacing: Space.p8) {
                    TextInput(placeholder: "home.example.net:7447 or https://hub.example.com", text: $newAddress, mono: true)
                        .accessibilityIdentifier("public-address-new")
                    Button("Add") {
                        let typed = newAddress.trimmingCharacters(in: .whitespaces)
                        Task { if await save(addresses + [typed]) { newAddress = "" } }
                    }
                    .buttonStyle(.secondary)
                    .disabled(newAddress.trimmingCharacters(in: .whitespaces).isEmpty)
                    .accessibilityIdentifier("public-address-add")
                }
                .padding(Theme.cellPadding)
                if let error {
                    Callout(.danger, title: error).padding([.horizontal, .bottom], Theme.cellPadding)
                }
            } else if let error {
                Callout(tone: .warning, title: "Couldn’t read \(machine.name)’s public addresses", message: error) {
                    Button("Try Again") {
                        self.error = nil
                        reads += 1
                    }
                    .buttonStyle(.secondary)
                }
                .padding(Theme.cellPadding)
            } else {
                SettingRow(label: "Reading its addresses…") { ProgressView().controlSize(.small) }
            }
        }
        .task(id: "\(machine.hostId) \(reads)") {
            guard addresses == nil else { return }
            do {
                addresses = try await fleet.publicAddresses(on: machine.hostId)
            } catch {
                self.error = describe(error)
            }
        }
        .destructiveConfirmation($removal)
    }

    /// Asks before removing `address` from the machine, which every device stops dialling.
    private func remove(_ address: String, from addresses: [String]) {
        removal = DestructiveAction(
            verb: "Remove", object: "public address", identity: address, scope: .machine(machine.name),
            consequences: ["Devices outside \(machine.name)’s networks stop dialling it the next time they connect."],
            recovery: "Add it again here.") {
            await save(addresses.filter { $0 != address }) ? nil : error
        }
    }

    /// Saves `wanted` on the machine, which normalizes each and refuses what no other device
    /// could reach; whether it took them.
    @discardableResult
    private func save(_ wanted: [String]) async -> Bool {
        do {
            addresses = try await fleet.setPublicAddresses(wanted, on: machine.hostId)
            error = nil
            return true
        } catch {
            self.error = describe(error)
            return false
        }
    }
}
