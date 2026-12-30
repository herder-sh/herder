import Herder
import SwiftUI
#if os(macOS)
import AppKit
#endif

/// How a new machine starts: This Mac or another computer, with the one-line install; or, under
/// Other ways, Kubernetes or a machine that runs herder already.
enum MachineSource: Hashable {
    /// Another computer, Linux or a Mac, with the one-line install.
    case install
    /// A hub in a Kubernetes cluster, from `deploy/hub.yaml`.
    case kubernetes
    /// A machine that runs herder already: `herder claim` there.
    case hasHerder
    /// The Mac this app runs on (P28.19): its install in Terminal, which opens the link here.
    case thisMac

    /// The segments over the step: This Mac beside Another computer on a Mac that runs no
    /// agents yet (`thisMac`), else none.
    static func tabs(thisMac: Bool) -> [MachineSource] {
        thisMac ? [.thisMac, .install] : []
    }

    /// The ways under Other ways.
    static let others: [MachineSource] = [.kubernetes, .hasHerder]

    var title: String {
        switch self {
        case .install: "Another computer"
        case .kubernetes: "A hub in Kubernetes"
        case .hasHerder: "A computer that runs herder already"
        case .thisMac: "This Mac"
        }
    }

    /// Where to run `command`.
    var runOn: String {
        switch self {
        case .install: "On that computer, in a terminal or over SSH, run:"
        case .kubernetes: "Where kubectl reaches your cluster, run:"
        case .hasHerder: "On that computer, run:"
        case .thisMac: "In Terminal on this Mac, run:"
        }
    }

    /// What prints the `herder://own` link that makes you the machine's owner.
    var command: String {
        switch self {
        case .install, .thisMac:
            "curl -fsSL https://herder.sh/install | sh\nherder service install"
        case .kubernetes:
            "kubectl apply -n herder -f https://raw.githubusercontent.com/herder-sh/herder/main/deploy/hub.yaml\nkubectl exec -it -n herder herder-hub-0 -- /herder claim"
        case .hasHerder:
            Self.claimCommand
        }
    }

    /// The line under the command: what it does.
    var note: String {
        switch self {
        case .install: ""
        case .kubernetes: "It runs a hub, which backs up your machines and keeps their secrets. Create its Secrets first, as deploy/README.md says."
        case .hasHerder: "It prints a link and a QR code that make you its owner, whether it has none yet or you own it from another device."
        case .thisMac: "This app is sandboxed and can’t install herder’s background service itself, so it’s one step in Terminal. "
            + "Then herder opens here with this Mac to approve."
        }
    }

    /// What to run on a machine, or a hub's: it prints the `herder://own` link that makes
    /// you its owner, whether it has none yet or you own it from another device.
    static let claimCommand = "herder claim"
}

/// Whether a new computer reaches your hub from any network, said before it installs, from the
/// hub's remote access: a public address, the Cloudflare tunnel or relay.
enum HubReach: Equatable {
    case anywhere(String)
    case homeOnly(String)

    var line: String {
        switch self {
        case .anywhere(let hub): "\(hub) has Remote access on, so a computer on any network reaches it."
        case .homeOnly(let hub): "\(hub) is on your home network only. Put that computer on the same network, or turn on Remote access."
        }
    }

    /// The hub's reach in `access`; nil with no hub, and while the hub has not said what it
    /// runs.
    static func of(_ access: FleetReach) -> HubReach? {
        guard let hub = access.hub.name else { return nil }
        if access.hub.address != nil || access.options.relay != nil || access.options.tunnel != nil {
            return .anywhere(hub)
        }
        return access.options.answered ? .homeOnly(hub) : nil
    }
}

/// What Add a machine adds: a machine whose `herder://own` link was scanned or pasted, or a hub
/// your machines back up to that this device has not signed in to.
enum AddMachineTarget: Hashable {
    case machine(ApprovalRequest)
    case hub(UnpairedHub)

    var name: String {
        switch self {
        case .machine(let request): request.name
        case .hub(let hub): hub.name
        }
    }
}

/// Where Add a machine is: the command to run, the machine to approve, or done.
enum AddMachineStep: Hashable {
    case install
    case approve(AddMachineTarget)
    /// Approved: the machine's host id here.
    case done(AddMachineTarget, HostId)
}

/// Who approves, as the approve step's card says it: you as your machines know you, with where
/// your passkey is kept, so you know which one Face ID will ask for.
struct Approver: Equatable {
    var name: String
    /// "Your passkey in Apple Passwords".
    var detail: String

    /// Before your machines have said who you are.
    static let unknown = Approver(name: "You", detail: "Your herder passkey")

    /// `person`, as your machines list you: their name, and where their passkeys are kept.
    static func of(_ person: PersonInfo?) -> Approver {
        guard let person else { return unknown }
        var homes: [String] = []
        for home in person.passkeys.compactMap({ PasskeyHome.name(aaguid: $0.aaguid) }) where !homes.contains(home) {
            homes.append(home)
        }
        let detail = switch homes.count {
        case 0: "Your herder passkey"
        case 1: "Your passkey in \(homes[0])"
        default: "Your passkey in \(homes.dropLast().joined(separator: ", ")) or \(homes.last ?? "")"
        }
        return Approver(name: person.name, detail: detail)
    }
}

/// Add a machine's offer to back the new machine up to a hub you own.
struct BackupOffer: Equatable {
    let hub: String
    var on = true
    var saved: SaveState?
}

/// Add › A computer to run agents, and Add machine: one sheet that runs Install, Approve, Done.
/// Install is This Mac or another computer (Kubernetes and a machine that has herder under Other
/// ways), with the command that prints the machine's `herder://own` link and, before it, whether
/// the computer will reach your hub; the Mac watches the clipboard for the link, the iPhone
/// scans its QR code. Approve shows the machine's name, the code its terminal shows and the passkey that
/// approves. Done lists your other devices and backs the machine up to a hub you own. A hub
/// your machines back up to is signed in to the same way. Any other herder link (a terminal's
/// `herder://login`, another device's `herder://fleet`) hands over to its own sheet.
// screen: add-machine
struct AddMachineSheet: View {
    let fleet: Fleet
    /// Replaces this sheet with another: the one a `herder://login` or `herder://fleet` link
    /// takes, or the code another device of yours scans.
    let present: (AppSheet) -> Void
    /// Starts a session on the new machine.
    let drafted: (Draft) -> Void
    /// Whether This Mac is offered beside another computer.
    let thisMac: Bool
    /// Back to Add's choices, when it opened from there.
    let back: (() -> Void)?
    @State private var source: MachineSource
    @State private var step: AddMachineStep
    @State private var text = ""
    @State private var hubs: [UnpairedHub] = []
    @State private var people: FleetPeople
    @State private var newName: String?
    @State private var error: String?
    @State private var scanning = false
    /// Whether herder answers on this Mac, while This Mac waits for its link.
    @State private var herderHere = false
    @State private var backup: BackupOffer?
    /// The new machine is linked to the offered hub, so the switch sets it rather than links.
    @State private var linked = false
    @Environment(\.dismiss) private var dismiss

    init(fleet: Fleet, source: MachineSource = .install, hub: UnpairedHub? = nil, scanning: Bool = false,
         thisMac: Bool = false, back: (() -> Void)? = nil,
         present: @escaping (AppSheet) -> Void, drafted: @escaping (Draft) -> Void) {
        self.fleet = fleet
        self.thisMac = thisMac
        self.back = back
        self.present = present
        self.drafted = drafted
        _source = State(initialValue: source)
        _step = State(initialValue: hub.map { .approve(.hub($0)) } ?? .install)
        _people = State(initialValue: FleetPeople(fleet: fleet))
        #if os(iOS)
        _scanning = State(initialValue: scanning)
        #endif
    }

    var body: some View {
        #if os(iOS)
        // The camera takes the sheet's place rather than opening over it.
        if scanning {
            PairScanner(scanned: { link in
                scanning = false
                take(link)
            }, close: { scanning = false })
            .presentationBackground(Theme.sheet)
        } else {
            sheet
        }
        #else
        sheet
            .task(id: step == .install) { await watchClipboard() }
            // Says once herder runs on this Mac, while This Mac waits for its link.
            .task(id: step == .install && source == .thisMac) {
                var claimed = false
                while step == .install && source == .thisMac && !Task.isCancelled {
                    herderHere = await LocalHerder.listening()
                    // The direct-download app's own daemon: its link comes from `herder claim`.
                    if herderHere && !claimed && ThisMacAgent.bundled && ThisMacAgent.shared.on {
                        claimed = true
                        do {
                            take(try await ThisMacAgent.claimLink())
                        } catch {
                            self.error = error.localizedDescription
                        }
                    }
                    try? await Task.sleep(for: .seconds(2))
                }
            }
        #endif
    }

    private var sheet: some View {
        RemoteAccessReader(fleet: fleet, hub: FleetReach.hub(among: fleet.machines)?.hostId) { access, _ in
            AddMachineView(source: $source, text: $text, newName: $newName, step: step, thisMac: thisMac,
                           reach: HubReach.of(access), back: back,
                           approver: approver, offersNewPasskey: fleet.machines.isEmpty,
                           paired: { fleet.machine(fingerprint: $0)?.name }, hubs: hubs,
                           devices: devices, backup: backup, error: error, herderHere: herderHere, actions: actions)
        }
            // `herder service install` opens this Mac's link in the app: it goes on to Approve here.
            .onChange(of: fleet.openedClaim, initial: true) {
                guard let request = fleet.openedClaim, step == .install else { return }
                fleet.openedClaim = nil
                take(.approve(request))
            }
            .task { await people.reload(fleet.machines) }
            .task { hubs = await fleet.unpairedHubs() }
            .task(id: step) { await settle() }
    }

    private var actions: AddMachineView.Actions {
        var actions = AddMachineView.Actions()
        #if os(iOS)
        actions.scan = { scanning = true }
        #endif
        actions.paste = {
            text = Clipboard.string ?? ""
            if let link = pairLink(in: text) { take(link) }
        }
        actions.approve = { await approve() }
        actions.decline = {
            text = ""
            error = nil
            step = .install
        }
        actions.signIn = { hub in
            error = nil
            step = .approve(.hub(hub))
        }
        actions.addDevice = !fleet.canShare ? nil : { present(.add(.phone)) }
        if case .done(.machine, let hostId) = step, runsSessions(hostId) {
            actions.startSession = {
                drafted(Draft(hostId: hostId))
                dismiss()
            }
        }
        actions.finish = { dismiss() }
        actions.addAnother = back
        actions.setBackup = { setBackup($0) }
        return actions
    }

    /// You as the machines know you, once they have said.
    private var approver: Approver {
        .of(Fleet.keyed(FleetPeople.me(fleet.machines), in: people.people))
    }

    /// Your devices: this one first, then the others your machines list.
    private var devices: [Directory.Device] {
        #if os(macOS)
        let this = Directory.Device(id: FleetPeople.thisClient, kind: .mac, current: true)
        #else
        let this = Directory.Device(id: FleetPeople.thisClient, kind: .phone, current: true)
        #endif
        return [this] + (people.directory(fleet.machines)?.devices.filter { !$0.current } ?? [])
    }

    /// Whether `hostId` runs sessions, rather than being a hub.
    private func runsSessions(_ hostId: HostId) -> Bool {
        fleet.machines.first { $0.hostId == hostId }.map { $0.hosts.isEmpty && $0.hub == nil } ?? true
    }

    /// A link scanned, pasted or copied: a machine's `herder://own` goes to Approve; any other
    /// link to the sheet that takes it, in this one's place.
    private func take(_ link: PairLink) {
        switch link {
        case .approve(let request) where request.kind == .machine:
            error = nil
            newName = nil
            step = .approve(.machine(request))
        default:
            present(link.sheet)
        }
    }

    private func approve() async {
        error = nil
        switch step {
        case .approve(let target):
            do {
                let hostId: HostId
                switch target {
                case .machine(let request):
                    let name = newName?.trimmingCharacters(in: .whitespacesAndNewlines)
                    guard let approved = try await fleet.approve(request, with: passkeyAuthenticator(),
                                                                 newPasskey: name?.isEmpty == false ? name : nil)
                    else { return }
                    hostId = approved
                case .hub(let hub):
                    hostId = try await fleet.signIn(hosts: [hub.address], fingerprint: hub.fingerprint,
                                                    with: passkeyAuthenticator())
                }
                step = .done(target, hostId)
            } catch {
                guard !isCancelled(error) else { return }
                if case .hub(let hub) = target {
                    self.error = "\(describe(error)). If \(hub.name) does not know you yet, run `\(MachineSource.claimCommand)` on its machine, then add it from Has herder."
                } else {
                    self.error = describe(error)
                }
            }
        default:
            return
        }
    }

    /// Once done, asks the machines for your devices again, and offers a hub you own to back
    /// a new machine up to, linking it at once, unless it backs up somewhere already: a machine
    /// claimed with your passkey is linked to your hub as it is claimed (herder-client-core).
    private func settle() async {
        guard case .done(let target, let hostId) = step else { return }
        await people.reload(fleet.machines)
        guard case .machine = target, runsSessions(hostId), let hub = fleet.backupHubs(for: hostId).first,
              case .nowhere? = try? await fleet.backupLink(of: hostId)
        else { return }
        backup = BackupOffer(hub: hub.name)
        setBackup(true)
    }

    private func setBackup(_ on: Bool) {
        guard case .done(_, let hostId) = step, let host = fleet.machines.first(where: { $0.hostId == hostId }),
              let hub = fleet.backupHubs(for: hostId).first
        else { return }
        backup?.on = on
        backup?.saved = .saving
        Task {
            do {
                if linked {
                    try await fleet.setHubLink(hostId, backup: on, secrets: on)
                } else if on {
                    try await fleet.link(host, to: hub, backup: true, secrets: true)
                    linked = true
                }
                backup?.saved = .saved
            } catch {
                backup?.on = linked && !on
                backup?.saved = .failed(describe(error))
            }
        }
    }

    #if os(macOS)
    /// While on Install, takes a herder link as soon as it is copied, from the terminal that
    /// printed it.
    private func watchClipboard() async {
        guard step == .install else { return }
        var seen = NSPasteboard.general.changeCount
        while !Task.isCancelled {
            try? await Task.sleep(for: .milliseconds(400))
            let count = NSPasteboard.general.changeCount
            guard count != seen else { continue }
            seen = count
            if let copied = Clipboard.string, let link = pairLink(in: copied) {
                text = copied
                take(link)
                return
            }
        }
    }
    #endif
}

/// Add a machine's steps on bindings and values alone, so they can be drawn without a fleet.
struct AddMachineView: View {
    /// What its buttons do; nil hides a button.
    struct Actions {
        /// Opens the camera, where there is one.
        var scan: (() -> Void)?
        var paste: () -> Void = {}
        var approve: () async -> Void = {}
        var decline: () -> Void = {}
        var signIn: (UnpairedHub) -> Void = { _ in }
        /// Opens the code another device of yours scans to sign in to the machine.
        var addDevice: (() -> Void)?
        var startSession: (() -> Void)?
        var finish: () -> Void = {}
        /// Back to Add's choices once done, when it opened from there.
        var addAnother: (() -> Void)?
        var setBackup: (Bool) -> Void = { _ in }
    }

    @Binding var source: MachineSource
    @Binding var text: String
    /// The name of the passkey to make now; nil to approve with the one you have.
    @Binding var newName: String?
    let step: AddMachineStep
    /// Whether This Mac is offered beside another computer.
    var thisMac = false
    /// Whether the new computer will reach your hub; nil with no hub, or before it says.
    var reach: HubReach?
    /// Back to Add's choices, from Install.
    var back: (() -> Void)?
    var approver = Approver.unknown
    /// On a device with no machines yet, someone new to herder can make a passkey here.
    var offersNewPasskey = false
    /// The name this device knows a machine of that fingerprint by, if added already.
    var paired: (String) -> String? = { _ in nil }
    /// Hubs your machines back up to that this device has not signed in to.
    var hubs: [UnpairedHub] = []
    var devices: [Directory.Device] = []
    var backup: BackupOffer?
    var error: String?
    /// Whether herder answers on this Mac, on This Mac.
    var herderHere = false
    var actions = Actions()
    /// The sheet's height on the Mac; by default each step's, so it fits what the step shows.
    var height: CGFloat?
    @Environment(\.touchLayout) private var touch

    /// Each step's height on the Mac: the content scrolls past it.
    private var stepHeight: CGFloat {
        switch step {
        case .install: touch ? 600 : source == .kubernetes ? 460 : 420
        case .approve: 500
        case .done: 520
        }
    }

    var body: some View {
        SheetScaffold(title: title, subtitle: subtitle, height: height ?? stepHeight, hint: hint,
                      back: step == .install ? back : nil) {
            switch step {
            case .install: install
            case .approve(let target): approving(target)
            case .done: done
            }
            if let error {
                Text(LocalizedStringKey(error)).font(Theme.meta).foregroundStyle(Theme.failure)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityIdentifier("add-machine-error")
            }
        } footer: {
            footer
        }
    }

    private var title: String {
        guard case .done(let target, _) = step else { return AddChoice.computer.heading(touch: touch) }
        switch target {
        case .machine: return "\(target.name) is yours"
        case .hub: return "Signed in to \(target.name)"
        }
    }

    private var subtitle: String {
        guard case .done(let target, _) = step else { return "" }
        switch target {
        case .machine: return "You’re its owner."
        case .hub: return "It knows you by your passkey."
        }
    }

    private var hint: String {
        switch step {
        case .install: ""
        case .approve(.machine): "You become its owner."
        case .approve(.hub): "It lets you in if you own it."
        case .done: ""
        }
    }

    private var link: PairLink? { pairLink(in: text) }

    // MARK: Install

    @ViewBuilder private var install: some View {
        let tabs = MachineSource.tabs(thisMac: thisMac || source == .thisMac)
        if tabs.contains(source) {
            SourcePicker(source: $source, tabs: tabs)
        }
        #if os(macOS)
        if touch { touchInstall } else { macInstall }
        #else
        touchInstall
        #endif
        if source != .thisMac && source != .kubernetes, let reach {
            switch reach {
            case .anywhere: AddNote(text: reach.line).accessibilityIdentifier("add-machine-reach")
            case .homeOnly: AddCheck(kind: .warning, text: reach.line).accessibilityIdentifier("add-machine-reach")
            }
        }
        if touch { otherWays }
    }

    #if os(macOS)
    /// The Mac's: the command, then the clipboard watched for the link it prints; for This Mac,
    /// herder starting here.
    @ViewBuilder private var macInstall: some View {
        if source == .thisMac && ThisMacAgent.bundled {
            // The direct-download app runs herder itself: a switch, not a Terminal step.
            SettingsGroup { RunAgentsHereRow() }
        } else {
            VStack(alignment: .leading, spacing: Space.p8) {
                Text(source.runOn).font(Theme.body).foregroundStyle(Theme.text)
                command
            }
        }
        if source == .thisMac && (!ThisMacAgent.bundled || ThisMacAgent.shared.on) {
            herderHereStatus
        } else if source != .thisMac {
            Text("Copy the link it prints. It appears here.").font(Theme.body).foregroundStyle(Theme.text)
                .fixedSize(horizontal: false, vertical: true)
            if !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && link == nil { notALink }
        }
    }
    #endif

    /// iPhone's and iPad's: the command, then its QR code to scan.
    @ViewBuilder private var touchInstall: some View {
        VStack(alignment: .leading, spacing: Space.p8) {
            Text(source.runOn).font(Theme.body).foregroundStyle(Theme.text)
            command
        }
        Text("It prints a QR code. Scan it here.").font(Theme.body).foregroundStyle(Theme.text)
        if !text.isEmpty && link == nil { notALink }
    }

    /// Kubernetes and a computer that runs herder already, and a hub of yours to sign in to; with
    /// one of them chosen, back to installing herder on a computer.
    private var otherWays: some View {
        Menu {
            if !MachineSource.tabs(thisMac: true).contains(source) {
                Button("Install herder on a computer") { source = .install }
            }
            ForEach(MachineSource.others.filter { $0 != source }, id: \.self) { other in
                Button(other.title) { source = other }
            }
            if !hubs.isEmpty {
                Divider()
                ForEach(hubs) { hub in
                    Button("Sign in to \(hub.name)") { actions.signIn(hub) }
                }
            }
        } label: {
            Text("Other ways").font(Theme.body).foregroundStyle(Theme.accent)
        }
        .menuStyle(.button)
        .buttonStyle(.plain)
        .menuIndicator(.hidden)
        .fixedSize()
        .accessibilityIdentifier("add-machine-other-ways")
    }

    private var command: some View {
        VStack(alignment: .leading, spacing: Space.p8) {
            CommandBlock(command: source.command)
            if !source.note.isEmpty {
                Text(LocalizedStringKey(source.note)).font(Theme.meta).foregroundStyle(Theme.tertiary)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    /// Whether this app bundles herder's daemon: the direct-download Mac app only.
    private static var herderBundled: Bool {
        #if os(macOS)
        ThisMacAgent.bundled
        #else
        false
        #endif
    }

    /// This Mac's: waiting for herder to run here, then for the link it opens here, which
    /// `herder claim` shows again.
    private var herderHereStatus: some View {
        HStack(alignment: .firstTextBaseline, spacing: Space.p8) {
            if herderHere {
                Image(systemName: "checkmark.circle.fill").foregroundStyle(Theme.success)
                Text(Self.herderBundled ? "herder is running on this Mac."
                     : "herder is running on this Mac. If it didn’t open here, run `herder claim` in Terminal.")
            } else {
                ProgressView().controlSize(.small)
                Text("Waiting for herder on this Mac…")
            }
        }
        .font(Theme.body)
        .foregroundStyle(Theme.secondary)
        .fixedSize(horizontal: false, vertical: true)
        .accessibilityIdentifier(herderHere ? "this-mac-running" : "this-mac-waiting")
    }

    private var notALink: some View {
        Text("That is not a herder link. Copy the whole `herder://own…` line the command printed.")
            .font(Theme.meta).foregroundStyle(Theme.failure)
            .fixedSize(horizontal: false, vertical: true)
    }

    // MARK: Approve

    @ViewBuilder private func approving(_ target: AddMachineTarget) -> some View {
        VStack(alignment: .leading, spacing: Space.p8) {
            Text(heading(target)).font(Theme.heading).foregroundStyle(Theme.text)
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityIdentifier("add-machine-heading")
            TargetCard(target: target)
            if case .machine(let request) = target, let name = paired(request.fingerprint) {
                Text("Already in your fleet as \(name).").font(Theme.meta).foregroundStyle(Theme.secondary)
            }
        }
        VStack(alignment: .leading, spacing: Space.p8) {
            Text("As").font(Theme.label).foregroundStyle(Theme.secondary)
            if let name = newName {
                newPasskey(name)
            } else {
                ApproverCard(approver: approver)
                if offersNewPasskey, case .machine = target {
                    Button("New to herder? Create a passkey") { newName = Fleet.deviceUserName }
                        .font(Theme.meta)
                        .buttonStyle(.plain)
                        .foregroundStyle(Theme.accent)
                }
            }
        }
    }

    private func heading(_ target: AddMachineTarget) -> String {
        switch target {
        case .machine: "Make \(target.name) yours"
        case .hub: "Sign in to \(target.name)"
        }
    }

    /// Someone new to herder: their name, which the passkey made now is saved under.
    @ViewBuilder private func newPasskey(_ name: String) -> some View {
        InputBox(placeholder: "Your name", text: Binding(get: { name }, set: { newName = $0 }))
            .accessibilityIdentifier("new-passkey-name")
        Text("A new passkey, saved in iCloud Keychain or your password manager. Anyone who uses herder already approves with theirs.")
            .font(Theme.meta).foregroundStyle(Theme.tertiary)
            .fixedSize(horizontal: false, vertical: true)
        Button("I have a herder passkey") { newName = nil }
            .font(Theme.meta)
            .buttonStyle(.plain)
            .foregroundStyle(Theme.accent)
    }

    // MARK: Done

    @ViewBuilder private var done: some View {
        SettingsList(title: "Your devices") {
            ForEach(Array(devices.enumerated()), id: \.element.id) { index, device in
                if index > 0 { RowDivider() }
                deviceRow(device)
            }
        }
        if let backup {
            SettingsList(title: "Backup") {
                SettingRow(label: "Back up to \(backup.hub)", hint: "Sessions and secrets", saved: backup.saved) {
                    Toggle("Back up to \(backup.hub)", isOn: Binding(get: { backup.on }, set: actions.setBackup))
                        .labelsHidden()
                        .toggleStyle(.settings)
                        .accessibilityIdentifier("back-up-new-machine")
                }
            }
        }
    }

    private func deviceRow(_ device: Directory.Device) -> some View {
        HStack(spacing: Space.p12) {
            Group {
                // One glyph family: done, not yet, not needed.
                if device.current {
                    Image(systemName: "checkmark.circle.fill").foregroundStyle(Theme.success)
                } else if device.kind == .terminal {
                    Image(systemName: "minus.circle").foregroundStyle(Theme.tertiary)
                } else {
                    Image(systemName: "circle.dashed").foregroundStyle(Theme.secondary)
                }
            }
            .font(Theme.title)
            .frame(width: 22)
            VStack(alignment: .leading, spacing: Space.p2) {
                Text(device.title).font(Theme.label).foregroundStyle(Theme.text)
                Text(Self.coverage(device)).font(Theme.meta).foregroundStyle(Theme.secondary)
            }
            Spacer(minLength: Space.p8)
            if !device.current, device.kind != .terminal, let addDevice = actions.addDevice {
                Button("Show code", action: addDevice).buttonStyle(.secondary).controlSize(.small)
            }
        }
        .padding(.horizontal, Theme.cellPadding)
        .padding(.vertical, Space.p8)
        .frame(minHeight: Theme.tallRowHeight)
    }

    /// The line under a device on Done: whether it can use the new machine yet.
    static func coverage(_ device: Directory.Device) -> String {
        if device.current { return "Signed in" }
        if device.kind == .terminal { return "Not needed" }
        return "Not on it yet"
    }

    // MARK: Footer

    @ViewBuilder private var footer: some View {
        switch step {
        case .install:
            if touch {
                VStack(spacing: Space.p6) {
                    if let scan = actions.scan {
                        FlowButton(title: "Scan the Code", symbol: "camera", forward: true, action: scan)
                            .accessibilityIdentifier("scan-pairing-code")
                    }
                    FlowButton(title: "Paste Link", action: actions.paste)
                        .accessibilityIdentifier("pairing-link")
                }
            } else {
                otherWays
                Spacer()
                // The clipboard is watched only from the sheet's opening: a link copied
                // before it is taken from here.
                FlowButton(title: "Paste Link", action: actions.paste)
                    .accessibilityIdentifier("pairing-link")
                FlowButton(title: "Cancel", action: actions.finish)
            }
        case .approve(let target):
            gap
            if case .machine = target {
                FlowButton(title: "Not mine", danger: true, action: actions.decline)
                    .accessibilityIdentifier("decline")
            }
            FlowButton(title: approveTitle(target), symbol: Biometry.name == "Face ID" ? "faceid" : "touchid", forward: true, run: actions.approve)
                .disabled(newName?.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty == true)
                .keyboardShortcut(.defaultAction)
                .accessibilityIdentifier("approve")
        case .done:
            gap
            if let addAnother = actions.addAnother {
                FlowButton(title: "Add Another", action: addAnother)
            }
            if let startSession = actions.startSession {
                FlowButton(title: "Start a session", action: startSession)
            }
            FlowButton(title: "Done", forward: true, action: actions.finish)
                .keyboardShortcut(.defaultAction)
                .accessibilityIdentifier("add-machine-done")
        }
    }

    /// Pushes the Mac's footer buttons to the right; the iPhone's fill the width.
    @ViewBuilder private var gap: some View {
        if !touch { Spacer() }
    }

    private func approveTitle(_ target: AddMachineTarget) -> String {
        if newName != nil { return "Create passkey and approve" }
        switch target {
        case .machine: return "Approve with \(Biometry.name)"
        case .hub: return "Sign in with \(Biometry.name)"
        }
    }
}

/// This Mac and Another computer, as a segmented control.
private struct SourcePicker: View {
    @Binding var source: MachineSource
    let tabs: [MachineSource]

    var body: some View {
        Picker("Where it runs", selection: $source) {
            ForEach(tabs, id: \.self) { option in
                Text(option.title).tag(option)
            }
        }
        .pickerStyle(.segmented)
        .labelsHidden()
        .frame(maxWidth: .infinity)
    }
}

/// What the link names, recognised by name: the machine, where it is, and the code its
/// terminal shows to compare; or the hub, and who backs up to it.
private struct TargetCard: View {
    let target: AddMachineTarget

    var body: some View {
        VStack(spacing: Space.p12) {
            HStack(spacing: Space.p12) {
                FlowMark(symbol: symbol)
                VStack(alignment: .leading, spacing: Space.p2) {
                    Text(target.name).font(Theme.title).foregroundStyle(Theme.text)
                        .accessibilityIdentifier("pair-grant")
                    Text(detail).font(Theme.monoSmall).foregroundStyle(Theme.tertiary).lineLimit(2)
                }
                Spacer(minLength: 0)
            }
            // The code to compare, large and centred, as every approval shows it.
            if case .machine(let request) = target {
                RowDivider()
                VStack(spacing: Space.p4) {
                    Text("Its terminal shows").font(Theme.meta).foregroundStyle(Theme.secondary)
                    Text(request.spokenCode)
                        .font(.system(.title2, design: .monospaced).weight(.semibold))
                        .tracking(2)
                        .foregroundStyle(Theme.text)
                        .textSelection(.enabled)
                        .accessibilityIdentifier("approval-code")
                }
                .frame(maxWidth: .infinity)
            }
        }
        .padding(Space.p12)
        .surface()
    }

    private var symbol: String {
        switch target {
        case .machine: "server.rack"
        case .hub: "lock.shield"
        }
    }

    private var detail: String {
        switch target {
        case .machine(let request): "\(request.about) · \(request.shortFingerprint)"
        case .hub(let hub): "\(ApprovalRequest.address(hub.address)) · \(ApprovalRequest.short(hub.fingerprint))"
        }
    }
}

/// The passkey that approves: whose, and where it is kept.
private struct ApproverCard: View {
    let approver: Approver

    var body: some View {
        HStack(spacing: Space.p12) {
            FlowMark(symbol: "key.fill")
            VStack(alignment: .leading, spacing: Space.p2) {
                Text(approver.name).font(Theme.title).foregroundStyle(Theme.text)
                    .accessibilityIdentifier("approver-name")
                Text(approver.detail).font(Theme.meta).foregroundStyle(Theme.secondary)
            }
            Spacer(minLength: 0)
        }
        .padding(Space.p12)
        .surface()
    }
}

/// The mark leading a card of the flow: its symbol on a raised tile.
private struct FlowMark: View {
    let symbol: String

    var body: some View {
        Image(systemName: symbol)
            .font(Theme.body)
            .foregroundStyle(Theme.secondary)
            .frame(width: 32, height: 32)
            .background(Theme.raised, in: .rect(cornerRadius: Radius.md))
    }
}

/// A footer button of a guided flow, in herder's button styles: the one forward step
/// `.primary`, the others `.secondary` or, `plain`, `.ghost`. Full width on the iPhone, its
/// title's width on the Mac. With `run`, a spinner while it runs.
private struct FlowButton: View {
    let title: String
    var symbol: String?
    var forward = false
    var plain = false
    /// Refuses, such as Not Mine: `.danger`.
    var danger = false
    var action: () -> Void = {}
    var run: (() async -> Void)?
    @State private var running = false
    @Environment(\.touchLayout) private var touch

    var body: some View {
        Button {
            guard let run else { return action() }
            running = true
            Task {
                await run()
                running = false
            }
        } label: {
            HStack(spacing: Space.p6) {
                if running {
                    ProgressView().controlSize(.small).tint(forward ? Theme.onAccent : Theme.text)
                } else if let symbol {
                    Image(systemName: symbol)
                }
                Text(title)
            }
            .frame(maxWidth: touch ? .infinity : nil)
        }
        .buttonStyle(HerderButtonStyle(forward ? .primary : danger ? .danger : plain ? .ghost : .secondary))
        .controlSize(touch ? .large : .regular)
        .disabled(running)
    }
}

/// A fingerprint in groups of four, easier to compare by eye.
func grouped(_ fingerprint: String) -> String {
    stride(from: 0, to: fingerprint.count, by: 4).map { start in
        let from = fingerprint.index(fingerprint.startIndex, offsetBy: start)
        return String(fingerprint[from..<(fingerprint.index(from, offsetBy: 4, limitedBy: fingerprint.endIndex) ?? fingerprint.endIndex)])
    }
    .joined(separator: " ")
}
