import Herder
import SwiftUI

/// The headers a proxy in front of a machine's tunnel wants on the upgrade, such as a
/// Cloudflare Access service token, typed one per line as `Name: value`. They stay on this
/// device: the machine and other devices never get them.
struct AddressHeaders {
    /// `text` as headers: each nonblank line `Name: value`; else what is wrong with a line.
    static func parse(_ text: String) -> Result<[String: String], AddressHeadersError> {
        var headers: [String: String] = [:]
        for line in text.split(whereSeparator: \.isNewline) {
            let line = line.trimmingCharacters(in: .whitespaces)
            if line.isEmpty { continue }
            guard let colon = line.firstIndex(of: ":") else {
                return .failure(AddressHeadersError(message: "“\(line)” is not Name: value"))
            }
            let name = line[..<colon].trimmingCharacters(in: .whitespaces)
            let value = line[line.index(after: colon)...].trimmingCharacters(in: .whitespaces)
            guard !name.isEmpty else {
                return .failure(AddressHeadersError(message: "“\(line)” names no header"))
            }
            headers[name] = value
        }
        return .success(headers)
    }

    /// What a tunnel address's row says of its headers: "Sends cf-access-client-id,
    /// cf-access-client-secret", or nothing.
    static func summary(_ names: [String]) -> String? {
        names.isEmpty ? nil : "Sends \(names.sorted().joined(separator: ", "))"
    }

    /// Whether `address` is a tunnel's URL, whose upgrade can carry headers.
    static func takesHeaders(_ address: String) -> Bool {
        address.hasPrefix("wss://") || address.hasPrefix("ws://")
    }
}

struct AddressHeadersError: Error, Equatable {
    let message: String
}

/// Where a sheet sets the headers of one of a machine's tunnel addresses.
struct HeaderTarget: Identifiable {
    let hostId: HostId
    let address: String
    /// The names it sends now; their values are not read back.
    let names: [String]

    var id: String { address }
}

/// Sets the headers one tunnel address sends on its upgrade. The values already set are not
/// shown: typing replaces them all, and an empty box removes them.
// screen: address-headers
struct AddressHeadersSheet: View {
    let fleet: Fleet
    let target: HeaderTarget
    @State private var text = ""
    @State private var error = ""
    @State private var removal: DestructiveAction?
    /// Set once the headers are removed, so the sheet closes after the confirmation does.
    @State private var removed = false
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        SheetScaffold(title: "Proxy headers", subtitle: target.address, height: 420,
                      hint: "Kept on this device only, never sent to the machine.") {
            FormField(label: "Headers", help: Self.help(target.names), error: error) {
                TextInput(placeholder: "CF-Access-Client-Id: …", text: $text, mono: true, lines: 3...6)
                    .accessibilityIdentifier("address-headers")
            }
        } footer: {
            if !target.names.isEmpty {
                Button("Remove Headers…") { remove() }.buttonStyle(.danger)
            }
            Button("Save") {
                switch AddressHeaders.parse(text) {
                case .success(let headers): save(headers)
                case .failure(let failure): error = failure.message
                }
            }
            .buttonStyle(.primary)
            .keyboardShortcut(.defaultAction)
            .accessibilityIdentifier("address-headers-save")
        }
        .destructiveConfirmation($removal)
        .onChange(of: removal?.id) {
            if removal == nil && removed { dismiss() }
        }
    }

    /// The field's help: the format, and what saving does to the headers sent now.
    static func help(_ names: [String]) -> String {
        let format = "One per line, as `Name: value`; for Cloudflare Access, a service token’s `CF-Access-Client-Id` and `CF-Access-Client-Secret`."
        guard let now = AddressHeaders.summary(names) else { return format }
        return "\(format) \(now) now; saving replaces them."
    }

    /// Asks before this device stops sending the headers to the address.
    private func remove() {
        let fleet = fleet
        let target = target
        let names = target.names.sorted().joined(separator: ", ")
        removal = DestructiveAction(
            verb: "Remove", object: "proxy headers", identity: names, detail: target.address, scope: .device,
            preposition: "on",
            consequences: ["A login proxy in front of \(target.address) may refuse this device’s connection."],
            recovery: "Paste the service token’s headers again.") {
            do {
                try fleet.setAddressHeaders(target.hostId, address: target.address, to: [:])
                removed = true
                return nil
            } catch {
                return describe(error)
            }
        }
    }

    private func save(_ headers: [String: String]) {
        do {
            try fleet.setAddressHeaders(target.hostId, address: target.address, to: headers)
            dismiss()
        } catch {
            self.error = describe(error)
        }
    }
}
