import Foundation
import Herder
import Observation
import SwiftUI

/// You, across the machines you are on: your passkeys, each with where it is kept, when it was
/// added and how many machines know it; your devices, each with how many machines it is on; and
/// the machines themselves. The You page and the Recovery page draw it.
struct You: Equatable {
    /// One of your passkeys, as the machines that know it list it.
    struct Passkey: Identifiable, Equatable {
        var key: PasskeyKey
        /// The machines that know you by it.
        var machines: [Directory.Column] = []
        /// Those of them that know you by it alone: removing it there would lock you out, so
        /// they keep it.
        var only: [Directory.Column] = []
        /// Whether this device signs with it.
        var thisDevice = false

        var id: String { key.credentialId }
        /// "1Password", from the AAGUID of the authenticator that made it; nil when it gave none.
        var store: String? { PasskeyStore.name(key.aaguid) }
        var addedAt: Date? { key.addedAt.flatMap(Timestamp.date) }
    }

    var person: Directory.Person
    /// The machines you are on.
    var columns: [Directory.Column]
    var passkeys: [Passkey]
    var devices: [Directory.Device]

    /// You from `directory`, with your passkeys as each machine lists them in `people`.
    /// `thisDevice` is the credential this device signs with.
    init(_ directory: Directory, people: [HostId: [PersonInfo]], thisDevice: String?) {
        let me = directory.me
        let columns = directory.columns.filter { me.roles[$0.id] != nil }
        var found: [String: Passkey] = [:]
        var order: [String] = []
        for column in columns {
            guard let mine = people[column.id]?.first(where: { $0.personId == me.id }) else { continue }
            for key in mine.passkeys {
                var passkey = found[key.credentialId] ?? Passkey(key: key, thisDevice: key.credentialId == thisDevice)
                if found[key.credentialId] == nil { order.append(key.credentialId) }
                // A machine added to before daemons kept these may lack them; another has them.
                if passkey.key.aaguid == nil { passkey.key.aaguid = key.aaguid }
                if let added = key.addedAt, passkey.key.addedAt.map({ added < $0 }) ?? true { passkey.key.addedAt = added }
                passkey.machines.append(column)
                if mine.passkeys.count == 1 { passkey.only.append(column) }
                found[key.credentialId] = passkey
            }
        }
        let passkeys = order.compactMap { found[$0] }
        self.init(person: me, columns: columns,
                  passkeys: passkeys.sorted { ($0.addedAt ?? .distantPast) < ($1.addedAt ?? .distantPast) },
                  devices: directory.devices)
    }

    init(person: Directory.Person, columns: [Directory.Column], passkeys: [Passkey], devices: [Directory.Device]) {
        self.person = person
        self.columns = columns
        self.passkeys = passkeys
        self.devices = devices
    }

    /// "Owner of 5 machines", "Owner of 3 machines · member of 2", "Member of 2 machines".
    var roles: String {
        let owned = columns.filter { person.roles[$0.id] == .owner }.count
        let member = columns.count - owned
        switch (owned, member) {
        case (0, 0): return "On no machines yet"
        case (_, 0): return "Owner of \(Self.machines(owned))"
        case (0, _): return "Member of \(Self.machines(member))"
        default: return "Owner of \(Self.machines(owned)) · member of \(member)"
        }
    }

    /// Whether losing one passkey still leaves you a way in.
    var covered: Bool { passkeys.count >= 2 }

    /// "2 passkeys in 2 places, and 3 devices."
    var coverage: String {
        let stores = passkeys.compactMap(\.store)
        let places = stores.count == passkeys.count ? Set(stores).count : nil
        let keys = passkeys.count == 1 ? "1 passkey" : "\(passkeys.count) passkeys"
        let devices = devices.count == 1 ? "1 device" : "\(devices.count) devices"
        if let places, places > 1 { return "\(keys) in \(places) places, and \(devices)." }
        return "\(keys) and \(devices)."
    }

    /// "on 5 machines", or "on 3 of 5 machines" when some do not know it.
    func reach(_ passkey: Passkey) -> String {
        passkey.machines.count == columns.count
            ? "on \(Self.machines(passkey.machines.count))"
            : "on \(passkey.machines.count) of \(Self.machines(columns.count))"
    }

    /// "on 5 machines", or "on 3 of 5 machines" when some do not know the device.
    func reach(_ device: Directory.Device) -> String {
        device.paired.count == columns.count
            ? "on \(Self.machines(device.paired.count))"
            : "on \(device.paired.count) of \(Self.machines(columns.count))"
    }

    /// The passkeys that stay once `passkey` is gone, as a sentence: "You’ll still sign in with
    /// your 1Password passkey."
    func afterRemoving(_ passkey: Passkey) -> String {
        let others = passkeys.filter { $0.id != passkey.id }
        guard !others.isEmpty else {
            return "This is your only passkey, so it can’t be removed. Add another first."
        }
        let stores = others.compactMap(\.store)
        let still = stores.count == others.count && !stores.isEmpty
            ? "You’ll still sign in with your \(Directory.list(Array(Set(stores)).sorted())) passkey\(others.count > 1 ? "s" : "")."
            : "You’ll still sign in with your other passkey\(others.count > 1 ? "s" : "")."
        let forget = passkey.only.isEmpty
            ? " Every machine forgets this one."
            : " \(Directory.list(passkey.only.map(\.name))) \(passkey.only.count == 1 ? "knows" : "know") you by this one "
                + "alone, so \(passkey.only.count == 1 ? "it keeps" : "they keep") it until you add another there."
        return still + forget
    }

    nonisolated static func machines(_ count: Int) -> String {
        count == 1 ? "1 machine" : "\(count) machines"
    }

    /// What tells `passkey` from another in the same manager: "Id 7Q2F…K9F9 · added Oct 3".
    nonisolated static func detail(_ passkey: Passkey) -> String {
        (["Id \(short(passkey.id))"] + [passkey.addedAt.map { "added \($0.formatted(.dateTime.month(.abbreviated).day()))" }]
            .compactMap(\.self)).joined(separator: " · ")
    }

    /// "7Q2F…K9F9": a credential id, short.
    nonisolated static func short(_ credentialId: String) -> String {
        credentialId.count <= 10 ? credentialId : "\(credentialId.prefix(4))…\(credentialId.suffix(4))"
    }
}

/// Where a passkey is kept, from the AAGUID of the authenticator that made it, for the ones
/// people use most (the community list at github.com/passkeydeveloper/passkey-authenticator-aaguids).
enum PasskeyStore {
    nonisolated static func name(_ aaguid: String?) -> String? {
        aaguid.flatMap { known[$0.lowercased()] }
    }

    static let known: [String: String] = [
        "fbfc3007-154e-4ecc-8c0b-6e020557d7bd": "Apple Passwords",
        "dd4ec289-e01d-41c9-bb89-70fa845d4bf2": "Apple Passwords",
        "bada5566-a7aa-401f-bd96-45619a55120d": "1Password",
        "d548826e-79b4-db40-a3d8-11116f7e8349": "Bitwarden",
        "ea9b8d66-4d01-1d21-3ce4-b6b48cb575d4": "Google Password Manager",
        "adce0002-35bc-c60a-648b-0b25f1f05503": "Chrome on Mac",
        "531126d6-e717-415c-9320-3d9aa6981239": "Dashlane",
        "b84e4048-15dc-4dd0-8640-f4f60813c8af": "NordPass",
        "0ea242b4-43c4-4a1b-8b17-dd6d0b6baec6": "Keeper",
        "50726f74-6f6e-5061-7373-50726f746f6e": "Proton Pass",
        "fdb141b2-5d84-443e-8a35-4698c205a502": "KeePassXC",
        "08987058-cadc-4b81-b6e1-30de50dcbe96": "Windows Hello",
        "ee882879-721c-4913-9775-3dfcce97072a": "YubiKey",
        "2fc0579f-8113-47ea-b116-bb5a8db9202a": "YubiKey",
        "cb69481e-8ff7-4039-93ec-0a2729a154a8": "YubiKey",
        "a4e9fc6d-4cbe-4758-b8ba-37598bb5bbaa": "YubiKey",
        "149a2021-8ef6-4133-96b8-81f8d5b7f1f5": "YubiKey",
    ]
}

/// Adding another passkey of yours to every machine you are on, one machine after the other.
/// The first makes it: your passkey approves, then the new one is created from that machine's
/// registration. Every other machine learns it from the first's listing, with an assertion by
/// the new passkey and one by yours over its challenge. A machine that fails is left to try
/// again; closing Face ID stops.
@MainActor @Observable
final class PasskeyAdding {
    enum State: Equatable {
        case waiting
        case adding
        case added
        case failed(String)

        /// Whether adding it there is still to do, or to try again.
        var pending: Bool {
            switch self {
            case .waiting, .failed: true
            case .adding, .added: false
            }
        }

        var title: String {
            switch self {
            case .waiting: "Waiting"
            case .adding: "Adding…"
            case .added: "Added"
            case .failed(let why): why
            }
        }
    }

    struct Row: Identifiable, Equatable {
        let id: HostId
        let name: String
        var state = State.waiting
    }

    typealias Send = @MainActor (HostId, CommandBody) async throws -> CommandResult
    /// Creates the new passkey from a machine's registration, where it is to be kept.
    typealias Create = @MainActor (PasskeyCreation, PasskeyPlace) async throws -> PasskeyRegistration
    /// Signs a challenge with the new passkey alone, by its credential id.
    typealias SignNew = @MainActor (PasskeyChallenge, String, PasskeyPlace) async throws -> PasskeyAssertion

    let personId: PersonId
    var place = PasskeyPlace.passwordManager
    private(set) var rows: [Row]
    private(set) var running = false
    private(set) var started = false
    /// The new passkey, once a machine has it, as that machine lists it.
    private(set) var key: PasskeyKey?
    private let send: Send
    private let sign: PasskeySigner
    private let create: Create
    private let signNew: SignNew

    init(personId: PersonId, machines: [Directory.Column], send: @escaping Send, sign: @escaping PasskeySigner,
         create: @escaping Create, signNew: @escaping SignNew) {
        self.personId = personId
        rows = machines.map { Row(id: $0.id, name: $0.name) }
        self.send = send
        self.sign = sign
        self.create = create
        self.signNew = signNew
    }

    /// A failure after the new passkey was made but before a machine took it: trying the next
    /// machine would make yet another.
    private struct Stop: Error {
        let error: Error
    }

    func run() async {
        guard !running else { return }
        running = true
        started = true
        defer { running = false }
        for index in rows.indices where rows[index].state.pending {
            rows[index].state = .adding
            do {
                if let key {
                    try await spread(key, to: rows[index].id)
                } else {
                    key = try await make(on: rows[index].id)
                }
                rows[index].state = .added
            } catch let stop as Stop {
                rows[index].state = .failed(describe(stop.error))
                return
            } catch where isCancelled(error) {
                rows[index].state = .waiting
                return
            } catch {
                rows[index].state = .failed(describe(error))
            }
        }
    }

    /// Makes the passkey on `hostId`: what it lists for it.
    private func make(on hostId: HostId) async throws -> PasskeyKey {
        guard case .passkeyChallenge(let challenge, let creation?) = try await send(hostId, .passkeyChallenge) else {
            throw HerderError.Local(detail: "the machine sent nothing to make a passkey from")
        }
        let assertion = try await sign(challenge)
        let registration = try await create(creation, place)
        do {
            _ = try await send(hostId, .addPasskey(passkey: .register(registration: registration), assertion: assertion))
            guard case .people(let people) = try await send(hostId, .listPeople),
                  let key = people.first(where: { $0.personId == personId })?.passkeys
                      .first(where: { $0.credentialId == registration.id })
            else {
                throw HerderError.Local(detail: "the machine did not list the new passkey")
            }
            return key
        } catch {
            throw Stop(error: error)
        }
    }

    /// Introduces the passkey to `hostId`; one it has already counts as added.
    private func spread(_ key: PasskeyKey, to hostId: HostId) async throws {
        guard case .passkeyChallenge(let challenge, _) = try await send(hostId, .passkeyChallenge) else {
            throw HerderError.Local(detail: "the machine did not send a challenge")
        }
        let byKey = try await signNew(challenge, key.credentialId, place)
        let assertion = try await sign(challenge)
        do {
            _ = try await send(hostId, .addPasskey(passkey: .existing(personId: personId, key: key, assertion: byKey),
                                                  assertion: assertion))
        } catch HerderError.Rejected(let info) where info.code == .conflict {
            return
        }
    }

    var added: Int { rows.filter { $0.state == .added }.count }
    var pending: Int { rows.filter(\.state.pending).count }

    /// The sheet's one line: what Face ID asks, or how it went.
    func summary(biometry: String) -> String {
        guard started else {
            return "herder adds it to your \(You.machines(rows.count)). \(biometry) asks for each one."
        }
        if running { return "Added to \(added) of \(rows.count) so far. You can close this; it carries on." }
        if pending == 0 { return "Added to all \(rows.count)." }
        return "Added to \(added) of \(rows.count). Try again once the rest can be reached."
    }
}

extension You {
    /// Removes `passkey` from every machine that knows it, but those that know you by it alone,
    /// each with your passkey's assertion over its own challenge: one that stays must sign.
    @MainActor static func remove(_ passkey: Passkey, send: PasskeyAdding.Send, sign: PasskeySigner) async throws {
        var failures: [String] = []
        for column in passkey.machines where !passkey.only.contains(column) {
            do {
                guard case .passkeyChallenge(let challenge, _) = try await send(column.id, .passkeyChallenge) else {
                    throw HerderError.Local(detail: "the machine did not send a challenge")
                }
                let assertion = try await sign(challenge)
                _ = try await send(column.id, .removePasskey(credentialId: passkey.id, assertion: assertion))
            } catch where isCancelled(error) {
                throw error
            } catch {
                failures.append("\(column.name): \(describe(error))")
            }
        }
        if !failures.isEmpty { throw HerderError.Local(detail: failures.joined(separator: "\n")) }
    }
}

// MARK: - The You page

/// The You page: you, your passkeys, your devices, and how to get back in. Passkeys open their
/// sheet; Add a passkey adds one to every machine you are on. With `devicesOnly`, the Hub
/// area's Devices (`HubDevices`): your devices alone.
// screen: you
struct YouPage: View {
    let fleet: Fleet
    @Binding var sheet: AppSheet?
    var devicesOnly = false
    @State private var people: FleetPeople
    @State private var shown: YouSheet?
    @State private var signingOut: DestructiveAction?
    @State private var error: String?
    @Environment(\.signPasskey) private var sign
    @Environment(\.pages) private var pages

    /// `people` are Hub's, for its Devices; You loads its own.
    init(fleet: Fleet, sheet: Binding<AppSheet?>, people: FleetPeople? = nil, devicesOnly: Bool = false) {
        self.fleet = fleet
        _sheet = sheet
        self.devicesOnly = devicesOnly
        _people = State(initialValue: people ?? FleetPeople(fleet: fleet))
    }

    var body: some View {
        let machines = fleet.machines
        let you = people.directory(machines).map { You($0, people: people.people, thisDevice: ThisDevicePasskey.credentialId) }
        ScrollView {
            VStack(alignment: .leading, spacing: Space.p24) {
                if let you {
                    if !devicesOnly { YouHeader(you: you) }
                    if let error {
                        Callout(.danger, title: "Couldn’t change the device", message: error).accessibilityIdentifier("you-error")
                    }
                    YouSections(you: you,
                                open: { shown = .passkey($0.id) },
                                addPasskey: { shown = .add },
                                signOut: { signingOut = signOutAction($0, machines: machines) },
                                signOutOf: { signingOut = signOutAction($0, of: $1, machines: machines) },
                                turnOn: { turnOn($0, on: $1, machines: machines) },
                                addDevice: fleet.canShare ? { sheet = .addDevice } : nil,
                                approveBrowser: fleet.machines.isEmpty ? nil : { sheet = .approveBrowser },
                                recovery: { pages.open(.recovery) },
                                devicesOnly: devicesOnly)
                } else if people.failures.isEmpty {
                    ProgressView().frame(maxWidth: .infinity, minHeight: 120)
                } else {
                    EmptyState(symbol: "exclamationmark.triangle",
                               title: devicesOnly ? "Couldn’t load your devices" : "Couldn’t load your passkeys",
                               message: people.failures.values.sorted().joined(separator: "\n")) {
                        Button("Try again") { Task { await people.reload(machines) } }.buttonStyle(.secondary)
                    }
                }
                if !devicesOnly { ThisAppSection(diagnostics: .shared) }
            }
            .pageColumn(width: Theme.settingsWidth)
        }
        .background(.ground)
        .navigationTitle(devicesOnly ? "Hub" : "You")
        .refreshable { await people.reload(machines) }
        // Hub's people, which Devices shows, are reloaded as the machines connect already.
        .task(id: machines.filter { $0.connection == .connected }.map(\.hostId)) {
            if !devicesOnly { await people.reload(machines) }
        }
        .sheet(item: $shown, onDismiss: { Task { await people.reload(machines) } }) { shown in
            if let you {
                switch shown {
                case .add:
                    AddPasskeySheet(fleet: fleet, you: you, sign: sign)
                case .passkey(let id):
                    if let passkey = you.passkeys.first(where: { $0.id == id }) {
                        PasskeySheet(fleet: fleet, you: you, passkey: passkey, sign: sign)
                    }
                }
            }
        }
        .destructiveConfirmation($signingOut)
    }

    /// Turns `column` back on for `device`, with your passkey: the machine trusts it again, and
    /// it joins the machine from your hub's list.
    private func turnOn(_ device: Directory.Device, on column: Directory.Column, machines: [Machine]) {
        let (people, sign, fleet) = (people, sign, fleet)
        error = nil
        Task {
            do {
                try await people.trust(device, on: column.id, machines: machines, sign: sign)
                // This device forgot the machine when it was turned off.
                if device.current { try fleet.unforget(column.id) }
            } catch where isCancelled(error) {
            } catch {
                self.error = describe(error)
            }
        }
    }

    /// What signing `device` out of the one machine `column` asks first. This device forgets the
    /// machine too, as it can't connect to it any more.
    private func signOutAction(_ device: Directory.Device, of column: Directory.Column, machines: [Machine]) -> DestructiveAction {
        let (people, sign, fleet) = (people, sign, fleet)
        return DestructiveAction(
            verb: "Sign out", object: "device", identity: device.current ? device.title : YouSections.name(device),
            detail: YouSections.detail(device), scope: .machine(column.name), preposition: "of",
            consequences: [device.current ? "This device stops using \(column.name) and forgets it."
                : "It can’t use \(column.name) after that; its sessions there stop updating on it."],
            recovery: "Turn the machine on again here.") {
            error = nil
            do {
                if device.current {
                    // The machine closes this device's connection as it signs it out, which can
                    // cut its answer off: forgetting it here is what counts.
                    do {
                        try await people.signOut(device, of: [column.id], machines: machines, sign: sign)
                    } catch where !isCancelled(error) {}
                    try fleet.forget(column.id)
                } else {
                    try await people.signOut(device, of: [column.id], machines: machines, sign: sign)
                }
            } catch where isCancelled(error) {
            } catch {
                return describe(error)
            }
            return nil
        }
    }

    /// What signing `device` out of `machines` asks first.
    private func signOutAction(_ device: Directory.Device, machines: [Machine]) -> DestructiveAction {
        let (people, sign) = (people, sign)
        return DestructiveAction(
            verb: "Sign out", object: "device", identity: YouSections.name(device),
            detail: YouSections.detail(device), scope: .allMachines,
            consequences: ["Every machine you are on forgets it."],
            recovery: "It can sign in again with your passkey.") {
            error = nil
            do {
                try await people.signOut(device, machines: machines, sign: sign)
            } catch where isCancelled(error) {
            } catch {
                return describe(error)
            }
            return nil
        }
    }
}

/// What the You page shows over itself.
enum YouSheet: Identifiable, Hashable {
    case add
    /// A passkey, by its credential id.
    case passkey(String)

    var id: Self { self }
}

/// Your avatar, name and what you are on the machines.
struct YouHeader: View {
    let you: You

    var body: some View {
        HStack(spacing: Space.p16) {
            Avatar(name: you.person.name, id: you.person.id, size: 52)
            VStack(alignment: .leading, spacing: Space.p4) {
                Text(you.person.name).font(Theme.page).foregroundStyle(Theme.text).lineLimit(2)
                    .fixedSize(horizontal: false, vertical: true)
                Text(you.roles).font(Theme.body).foregroundStyle(Theme.secondary).lineLimit(1)
            }
            Spacer(minLength: 0)
        }
        .padding(.top, Space.p16)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("you-header")
    }
}

/// The You page's sections: Passkeys, Devices and Recovery; with `devicesOnly`, Devices alone.
/// Each passkey row says where it is kept and ends in its credential id, so two kept in one
/// place never read alike.
struct YouSections: View {
    let you: You
    let open: (You.Passkey) -> Void
    let addPasskey: () -> Void
    let signOut: (Directory.Device) -> Void
    /// Signs a device out of a machine: each device's switch per machine, when turned off.
    var signOutOf: ((Directory.Device, Directory.Column) -> Void)?
    /// Lets a device back on a machine: its switch there, when turned on.
    var turnOn: ((Directory.Device, Directory.Column) -> Void)?
    /// Opens Add a Device, while this device has machines to share.
    var addDevice: (() -> Void)?
    /// Opens Approve a Browser, for a browser signing in to a hub's web hostname.
    var approveBrowser: (() -> Void)?
    let recovery: () -> Void
    /// Only the devices, for the Hub area's Devices.
    var devicesOnly = false
    /// When the devices' last-seen times are counted from.
    var now = Date()

    var body: some View {
        VStack(alignment: .leading, spacing: Space.p24) {
            if !devicesOnly {
                VStack(alignment: .leading, spacing: Space.p8) {
                    SectionHeader("Passkeys", count: you.passkeys.count)
                    SettingsGroup {
                        ForEach(you.passkeys) { passkey in
                            passkeyRow(passkey)
                            RowDivider()
                        }
                        AddRow(title: Self.adding("Add a passkey"), action: addPasskey)
                            .accessibilityIdentifier("you-add-passkey")
                    }
                }
            }
            VStack(alignment: .leading, spacing: Space.p8) {
                SectionHeader("Devices", count: you.devices.count)
                SettingsGroup {
                    ForEach(Array(you.devices.enumerated()), id: \.element.id) { index, device in
                        if index > 0 { RowDivider() }
                        deviceRow(device)
                        machineSwitches(device)
                    }
                    if let addDevice {
                        if !you.devices.isEmpty { RowDivider() }
                        AddRow(title: Self.adding("Add a device"), action: addDevice)
                            .accessibilityIdentifier("you-add-device")
                    }
                }
                if signOutOf != nil {
                    Text(Self.switchesNote).font(Theme.meta).foregroundStyle(Theme.tertiary)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            if !devicesOnly, let approveBrowser {
                VStack(alignment: .leading, spacing: Space.p8) {
                    SectionHeader("Browsers")
                    SettingsGroup {
                        AddRow(title: Self.adding("Approve a browser"), action: approveBrowser)
                            .accessibilityIdentifier("you-approve-browser")
                    }
                }
            }
            if !devicesOnly {
                recoverySection
            }
        }
    }

    private var recoverySection: some View {
        VStack(alignment: .leading, spacing: Space.p8) {
            SectionHeader("Recovery")
            SettingsGroup {
                DataRow(title: "If you lose your devices", subtitle: Self.cover(you), open: recovery) {
                    EmptyView()
                }
                .accessibilityIdentifier("you-recovery")
            }
        }
    }

    /// "Add a passkey…" on the Mac, where it opens a sheet; "Add a passkey" on the iPhone.
    static func adding(_ title: String) -> String {
        #if os(macOS)
        title + "…"
        #else
        title
        #endif
    }

    /// "Mac", "iPhone", "Terminal on trash-can-01".
    /// What tells `device` from another of its kind: "Id herder-ios · last seen 2 hours ago".
    nonisolated static func detail(_ device: Directory.Device) -> String {
        (["Id \(device.id)"] + [device.lastSeen.map { "last seen \($0.formatted(.relative(presentation: .named, unitsStyle: .wide)))" }]
            .compactMap(\.self)).joined(separator: " · ")
    }

    static func name(_ device: Directory.Device) -> String {
        switch device.kind {
        case .mac: device.name ?? "Mac"
        case .phone: device.name ?? "iPhone"
        case .terminal: device.host.map { "Terminal on \($0)" } ?? "Terminal"
        }
    }

    /// A row's mark: its symbol in a grey circle, as the design gallery's machine rows draw it.
    static func mark(_ symbol: String) -> some View {
        Image(systemName: symbol).font(Theme.body).foregroundStyle(Theme.secondary)
            .frame(width: 28, height: 28)
            .background(Theme.raised, in: .circle)
    }

    /// The Recovery row's line: covered and how, or what to add.
    static func cover(_ you: You) -> String {
        you.covered ? "Covered: \(you.coverage.dropLast())" : "Add a second passkey so losing one never locks you out"
    }

    /// "Apple Passwords", or "Passkey" when the machines were not told where it is kept.
    static func title(_ passkey: You.Passkey) -> String {
        passkey.store ?? "Passkey"
    }

    /// "added Nov 11", and "on 3 of 5 machines" when some do not know it. When another passkey is
    /// kept in the same place, its id goes first, as it alone tells the two apart. "this device"
    /// leads the line, in every row alike, rather than a tag that moves with the row's width.
    func summary(_ passkey: You.Passkey) -> String {
        let shared = you.passkeys.filter { $0.store == passkey.store }.count > 1
        let added = passkey.addedAt.map { "added \($0.formatted(.dateTime.month(.abbreviated).day()))" }
        let reach = passkey.machines.count < you.columns.count ? you.reach(passkey) : nil
        return [passkey.thisDevice ? Self.thisDevice : nil, shared ? You.short(passkey.id) : nil, added, reach]
            .compactMap(\.self).joined(separator: " · ")
    }

    /// "on 5 machines · seen 2 hours ago", "this device · on 5 machines", or for a terminal
    /// "herder login · 1 machine".
    func summary(_ device: Directory.Device) -> String {
        let reach = device.kind == .terminal ? "herder login · \(You.machines(device.paired.count))" : you.reach(device)
        return device.current ? "\(Self.thisDevice) · \(reach)" : "\(reach) · seen \(device.seen(now: now))"
    }

    static let thisDevice = "this device"

    /// Under the devices: what a machine's switch does.
    static let switchesNote = "Turn a machine off to sign that device out of it, and on to let it back in. "
        + "A new machine of yours is on for every device."

    /// A switch per machine you are on, under `device`'s row: on while it is signed in there.
    /// Turning one off signs it out there; turning it on lets it back in with your passkey, for
    /// a device your hub knows.
    @ViewBuilder private func machineSwitches(_ device: Directory.Device) -> some View {
        if let signOutOf, device.kind != .terminal {
            ForEach(you.columns) { column in
                let on = device.paired[column.id] != nil
                SwitchRow(title: column.name, isOn: Binding(get: { on }, set: { wanted in
                    if wanted { turnOn?(device, column) } else { signOutOf(device, column) }
                }))
                    .disabled(!on && (turnOn == nil || device.card == nil))
                    .padding(.leading, 40)
                    .accessibilityIdentifier("you-device-\(device.id)-on-\(column.id)")
            }
        }
    }

    private func passkeyRow(_ passkey: You.Passkey) -> some View {
        DataRow(title: Self.title(passkey), subtitle: summary(passkey), open: { open(passkey) }) {
            Self.mark("key")
        } accessories: {
            EmptyView()
        }
        .accessibilityIdentifier("you-passkey-\(passkey.id)")
    }

    @ViewBuilder private func deviceRow(_ device: Directory.Device) -> some View {
        if device.current {
            DataRow(title: Self.name(device), subtitle: summary(device)) {
                Self.mark(device.symbol)
            } accessories: {
                EmptyView()
            }
            .accessibilityIdentifier("you-device-\(device.id)")
        } else {
            DataRow(title: Self.name(device), subtitle: summary(device), open: nil) {
                Self.mark(device.symbol)
            } accessories: {
                EmptyView()
            } menu: {
                Button("Sign out…", role: .destructive) { signOut(device) }
            }
            .accessibilityIdentifier("you-device-\(device.id)")
        }
    }
}

/// A row of the You page: a symbol in its tile, the title with an optional tag beside it, one
/// line of summary, then what goes at the end.
struct YouRow<Trailing: View>: View {
    let symbol: String
    let title: String
    var tag: String?
    let summary: Text
    @ViewBuilder var trailing: Trailing

    var body: some View {
        HStack(spacing: 12) {
            Image(systemName: symbol)
                .font(.body)
                .foregroundStyle(Theme.secondary)
                .frame(width: 32, height: 32)
                .background(Theme.raised, in: .rect(cornerRadius: 8))
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 8) {
                    Text(title).font(Theme.body.weight(.medium)).foregroundStyle(Theme.text).lineLimit(1)
                    if let tag { Pill(text: tag).fixedSize() }
                }
                summary.font(.caption).foregroundStyle(Theme.secondary).lineLimit(2)
            }
            .layoutPriority(1)
            Spacer(minLength: 8)
            trailing
        }
        .padding(.horizontal, Theme.cellPadding)
        .padding(.vertical, 10)
        .frame(minHeight: Theme.tallRowHeight)
        .contentShape(.rect)
    }
}

extension Directory.Device {
    var symbol: String {
        switch kind {
        case .mac: "laptopcomputer"
        case .phone: "iphone"
        case .terminal: "apple.terminal"
        }
    }
}

// MARK: - A passkey's sheet

/// One passkey: where it is kept, when it was added, the machines that know it and its
/// credential id, with Remove, which says what still works afterwards. The last passkey has no
/// Remove.
// screen: passkey
struct PasskeySheet: View {
    let fleet: Fleet
    let you: You
    let passkey: You.Passkey
    let sign: PasskeySigner
    @State private var confirming: DestructiveAction?
    @State private var removing = false
    @State private var error: String?
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        PasskeyDetails(you: you, passkey: passkey, removing: removing, error: error) { confirming = removal() }
            .destructiveConfirmation($confirming)
    }

    /// What removing the passkey asks first.
    private func removal() -> DestructiveAction {
        DestructiveAction(
            verb: "Remove", object: "passkey", identity: passkey.store ?? "passkey",
            detail: You.detail(passkey), scope: .allMachines, consequences: [you.afterRemoving(passkey)]) {
            remove()
            return nil
        }
    }

    private func remove() {
        let client = fleet.client
        removing = true
        error = nil
        Task {
            defer { removing = false }
            do {
                try await You.remove(passkey, send: { try await client.send(hostId: $0, command: $1) }, sign: sign)
                dismiss()
            } catch where isCancelled(error) {
            } catch {
                self.error = describe(error)
            }
        }
    }
}

/// What `PasskeySheet` draws.
struct PasskeyDetails: View {
    let you: You
    let passkey: You.Passkey
    var removing = false
    var error: String?
    let remove: () -> Void

    var body: some View {
        DetailSheet(title: passkey.store.map { "\($0) passkey" } ?? "Passkey", id: You.short(passkey.id),
                    destructive: you.passkeys.count > 1 ? (removing ? "Removing…" : "Remove passkey…") : "",
                    onDestructive: { if !removing { remove() } }) {
            KeyValueList(keyWidth: 96) {
                KeyValueRow("Added", passkey.addedAt?.formatted(.dateTime.month(.abbreviated).day().year()) ?? "—")
                KeyValueRow("Credential", passkey.id, mono: true, copyable: true)
            }
            VStack(alignment: .leading, spacing: Space.p8) {
                SectionHeader("Known by", count: passkey.machines.count)
                SettingsGroup {
                    ForEach(Array(passkey.machines.enumerated()), id: \.element.id) { index, machine in
                        if index > 0 { RowDivider() }
                        DataRow(title: machine.name) { EmptyView() }
                    }
                }
            }
            if you.passkeys.count == 1 {
                Text(you.afterRemoving(passkey))
                    .font(Theme.meta).foregroundStyle(Theme.tertiary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if let error {
                Callout(.danger, title: "Couldn’t remove it everywhere", message: error)
            }
        }
        .accessibilityIdentifier("passkey-sheet")
    }
}

// MARK: - Add a passkey

/// Add a passkey: where to keep it, then adding it to every machine you are on, live.
// screen: add-passkey
struct AddPasskeySheet: View {
    @State private var adding: PasskeyAdding

    init(fleet: Fleet, you: You, sign: @escaping PasskeySigner, authenticator: Authenticator = passkeyAuthenticator()) {
        let client = fleet.client
        let connected = Set(fleet.machines.filter { $0.connection == .connected }.map(\.hostId))
        // The connected machines first, so the passkey is made on one that answers.
        let machines = you.columns.filter { connected.contains($0.id) } + you.columns.filter { !connected.contains($0.id) }
        let name = you.person.name
        _adding = State(initialValue: PasskeyAdding(
            personId: you.person.id, machines: machines,
            send: { try await client.send(hostId: $0, command: $1) },
            sign: sign,
            create: { creation, place in
                guard let challenge = Data(base64URL: creation.challenge), let user = Data(base64URL: creation.userHandle) else {
                    throw HerderError.Local(detail: "the machine sent a registration that is not base64url")
                }
                return try await authenticator.register(name: name, userId: user, challenge: challenge, on: place)
            },
            signNew: { challenge, credentialId, place in
                guard let bytes = Data(base64URL: challenge.challenge), let id = Data(base64URL: credentialId) else {
                    throw HerderError.Local(detail: "the machine sent a challenge that is not base64url")
                }
                return try await authenticator.assert(challenge: bytes, credentialId: id, on: place)
            }))
    }

    var body: some View {
        AddPasskeyView(adding: adding)
    }
}

/// What `AddPasskeySheet` draws: the two places to keep it, then each machine with how adding
/// it there went.
struct AddPasskeyView: View {
    @Bindable var adding: PasskeyAdding
    var biometry = Biometry.name
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        SheetScaffold(title: "Add a passkey", subtitle: "Keep a second passkey, so losing one never locks you out.",
                      // Two choices need about half the room the machines' list does.
                      height: adding.started ? 560 : 340, hint: adding.summary(biometry: biometry)) {
            if adding.started {
                SettingsGroup {
                    ForEach(Array(adding.rows.enumerated()), id: \.element.id) { index, row in
                        if index > 0 { RowDivider() }
                        AddingRow(row: row)
                    }
                }
            } else {
                VStack(spacing: Space.p8) {
                    PlaceChoice(symbol: "key", title: "In another password manager",
                                detail: "1Password, Bitwarden… you pick it next. Not the one this device uses.",
                                picked: adding.place == .passwordManager) { adding.place = .passwordManager }
                    PlaceChoice(symbol: "key.horizontal", title: "On a security key", detail: "A YubiKey or similar.",
                                picked: adding.place == .securityKey) { adding.place = .securityKey }
                }
            }
        } footer: {
            Spacer()
            if !adding.started {
                Button("Create passkey") { Task { await adding.run() } }
                    .buttonStyle(.primary)
                    .keyboardShortcut(.defaultAction)
                    .accessibilityIdentifier("create-passkey")
            } else if adding.pending > 0 && !adding.running {
                Button("Done") { dismiss() }.buttonStyle(.secondary)
                Button("Try again") { Task { await adding.run() } }
                    .buttonStyle(.primary)
                    .keyboardShortcut(.defaultAction)
            } else {
                // While it runs, closing is the one thing to do: the adding carries on.
                Button("Done") { dismiss() }
                    .buttonStyle(.primary)
                    .keyboardShortcut(.defaultAction)
            }
        }
    }
}

/// One place to keep the new passkey, ticked when picked.
private struct PlaceChoice: View {
    let symbol: String
    let title: String
    let detail: String
    let picked: Bool
    let pick: () -> Void

    var body: some View {
        Button(action: pick) {
            HStack(spacing: Space.p12) {
                Image(systemName: symbol).font(.title3).foregroundStyle(Theme.secondary).frame(width: 32)
                VStack(alignment: .leading, spacing: Space.p2) {
                    Text(title).font(Theme.title).foregroundStyle(Theme.text)
                    Text(detail).font(Theme.meta).foregroundStyle(Theme.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
                Spacer(minLength: Space.p8)
                Image(systemName: picked ? "checkmark.circle.fill" : "circle")
                    .font(.title3).foregroundStyle(picked ? Theme.text : Theme.tertiary)
            }
            .padding(Theme.cellPadding)
            .surface(fill: Theme.cardInSheet, border: Theme.stroke)
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(picked ? .isSelected : [])
    }
}

/// A machine the new passkey goes to: ✓ added, a spinner while adding, a dashed ring waiting,
/// and `!` with why where it failed.
private struct AddingRow: View {
    let row: PasskeyAdding.Row

    var body: some View {
        HStack(alignment: .top, spacing: Space.p12) {
            glyph.frame(width: 22, height: 22)
            VStack(alignment: .leading, spacing: Space.p2) {
                Text(row.name).font(Theme.label).foregroundStyle(Theme.text).lineLimit(1)
                Text(row.state.title).font(Theme.meta).foregroundStyle(tint)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, Theme.cellPadding)
        .padding(.vertical, Space.p12)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("adding-\(row.id)")
    }

    @ViewBuilder private var glyph: some View {
        switch row.state {
        case .adding: ProgressView().controlSize(.small).tint(Theme.running)
        case .added: Image(systemName: "checkmark.circle.fill").foregroundStyle(Theme.success)
        case .waiting: Image(systemName: "circle.dashed").foregroundStyle(Theme.tertiary)
        case .failed: Image(systemName: "exclamationmark.circle.fill").foregroundStyle(Theme.failure)
        }
    }

    private var tint: Color {
        switch row.state {
        case .added, .failed: Theme.secondary
        case .waiting, .adding: Theme.tertiary
        }
    }
}

// MARK: - Recovery

/// If you lose your devices: how to get back in, written down before it is needed, and whether
/// you are covered.
// screen: recovery
struct RecoveryPage: View {
    let fleet: Fleet
    @State private var people: FleetPeople
    @State private var adding = false
    @Environment(\.signPasskey) private var sign

    init(fleet: Fleet) {
        self.fleet = fleet
        _people = State(initialValue: FleetPeople(fleet: fleet))
    }

    var body: some View {
        let machines = fleet.machines
        let you = people.directory(machines).map { You($0, people: people.people, thisDevice: ThisDevicePasskey.credentialId) }
        ScrollView {
            RecoveryView(you: you) { adding = true }
                .pageColumn(width: Theme.settingsWidth)
        }
        .background(.ground)
        .navigationTitle("If you lose your devices")
        .task(id: machines.filter { $0.connection == .connected }.map(\.hostId)) { await people.reload(machines) }
        .sheet(isPresented: $adding, onDismiss: { Task { await people.reload(machines) } }) {
            if let you { AddPasskeySheet(fleet: fleet, you: you, sign: sign) }
        }
    }
}

/// What `RecoveryPage` draws: whether you are covered, then the three cases.
struct RecoveryView: View {
    /// Nil until the machines have listed you.
    let you: You?
    let addPasskey: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: Space.p20) {
            Text("If you lose your devices").font(Theme.page).foregroundStyle(Theme.text).padding(.top, Space.p16)
            if let you {
                if you.covered {
                    Callout(.success, title: "You’re covered", message: you.coverage)
                        .accessibilityIdentifier("recovery-covered")
                } else {
                    Callout(tone: .warning, title: "Add a second passkey",
                            message: "With one passkey, losing it locks you out of every machine.") {
                        Button(YouSections.adding("Add a passkey"), action: addPasskey).buttonStyle(.primary)
                    }
                    .accessibilityIdentifier("recovery-add-passkey")
                }
            }
            SettingsGroup {
                RecoveryCase(symbol: "iphone", title: "Lost one device",
                             detail: "Sign it out from any other: You › Devices. It can’t use your machines after that.")
                RowDivider()
                RecoveryCase(symbol: "key", title: "Lost every device",
                             detail: "Your passkey is synced. On a new device choose **Get started › I already have a herder passkey**, then run `herder\u{00A0}claim` on any machine and scan it.")
                RowDivider()
                RecoveryCase(symbol: "apple.terminal", title: "Lost your passkeys too",
                             detail: "Anyone with a shell on a machine can run `herder\u{00A0}claim` to become its owner. Do it on each, then remove the old you.")
            }
        }
    }
}

/// One way to get back in: what was lost, and what to do.
private struct RecoveryCase: View {
    let symbol: String
    let title: String
    let detail: String

    var body: some View {
        HStack(alignment: .top, spacing: Space.p12) {
            Image(systemName: symbol)
                .font(.body)
                .foregroundStyle(Theme.secondary)
                .frame(width: 24, height: 20)
            VStack(alignment: .leading, spacing: Space.p4) {
                Text(title).font(Theme.title).foregroundStyle(Theme.text)
                Text(LocalizedStringKey(detail)).font(Theme.body).foregroundStyle(Theme.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, Theme.cellPadding)
        .padding(.vertical, Space.p12)
    }
}

// MARK: - Demo

/// The You the mockup draws (design/onboarding, flow 4): Tomas, owner of five machines, with a
/// passkey in Apple Passwords this device uses and one in 1Password, a Mac, an iPhone and a
/// terminal. The screenshot tests draw it.
extension You {
    static func demo(now: Date) -> You {
        let names = ["trash-can-01", "draugelis", "work-mbp", "mini-k8s", "studio"]
        let columns = names.map { Directory.Column(id: $0, name: $0) }
        let all = Dictionary(uniqueKeysWithValues: names.map { ($0, [$0 + "-device"]) })
        let apple = PasskeyKey(credentialId: "Ap9xK2mQ7vLwR4tZ", publicKey: "{}",
                               aaguid: "fbfc3007-154e-4ecc-8c0b-6e020557d7bd", addedAt: "2026-10-03T09:00:00Z")
        let onePassword = PasskeyKey(credentialId: "7Q2FbN8sHc1JdK9F9", publicKey: "{}",
                                     aaguid: "bada5566-a7aa-401f-bd96-45619a55120d", addedAt: "2026-11-11T09:00:00Z")
        return You(
            person: Directory.Person(id: "tomas-1", name: "Tomas",
                                     roles: Dictionary(uniqueKeysWithValues: names.map { ($0, .owner) })),
            columns: columns,
            passkeys: [Passkey(key: apple, machines: columns, thisDevice: true), Passkey(key: onePassword, machines: columns)],
            devices: [
                Directory.Device(id: "herder-ios", kind: .phone, lastSeen: now.addingTimeInterval(-2 * 3600), paired: all),
                Directory.Device(id: "herder-macos", kind: .mac, lastSeen: now, current: true, paired: all),
                // A workhorse: it runs agents for work-mbp, and uses no other machine.
                Directory.Device(id: "herder-macos (Work MacBook Pro)", kind: .mac, name: "Work MacBook Pro",
                                 lastSeen: now.addingTimeInterval(-600), paired: ["work-mbp": ["mbp-device"]]),
                Directory.Device(id: "herder-tui", kind: .terminal, host: "trash-can-01",
                                 lastSeen: now.addingTimeInterval(-86400), paired: ["trash-can-01": ["tui"]]),
            ])
    }
}
