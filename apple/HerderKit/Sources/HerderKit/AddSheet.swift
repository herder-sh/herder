import Foundation
import Herder
import Observation
import SwiftUI

/// What Hub › Add adds, asked in plain words: a phone or tablet of yours, a web browser, or a
/// computer that runs agents. Each opens the one step to take on the new device.
enum AddChoice: CaseIterable, Hashable {
    case phone, browser, computer

    /// The row's title. On iPhone or iPad (`touch`), the phone is another one.
    func title(touch: Bool) -> String {
        switch self {
        case .phone: touch ? "Another iPhone or iPad" : "Your iPhone or iPad"
        case .browser: "A web browser"
        case .computer: "A computer to run agents"
        }
    }

    /// The row's line under it; `thisMac` on a Mac that runs no agents yet, which can be added too.
    func subtitle(thisMac: Bool) -> String {
        switch self {
        case .phone: "Use herder on your phone"
        case .browser: "Use herder at \(WebApp.address) on any computer"
        case .computer: thisMac ? "A Mac or Linux computer, or this Mac" : "A Mac or Linux computer"
        }
    }

    var symbol: String {
        switch self {
        case .phone: "iphone"
        case .browser: "globe"
        case .computer: "desktopcomputer"
        }
    }

    /// The step's title; shorter on iPhone or iPad (`touch`).
    func heading(touch: Bool) -> String {
        switch self {
        case .phone: touch ? "Add an iPhone or iPad" : "Add your iPhone or iPad"
        case .browser: "Add a web browser"
        case .computer: touch ? "Add a computer" : "Add a computer to run agents"
        }
    }

    var identifier: String {
        switch self {
        case .phone: "add-phone"
        case .browser: "add-browser"
        case .computer: "add-computer"
        }
    }

    /// Whether it signs in as you, so this device must know you by your passkey on a machine
    /// (`Fleet.canShare`): a phone and a browser do; a computer is approved as a new machine.
    var signsInAsYou: Bool { self != .computer }

    /// Whether Add offers this Mac as a computer to run agents: on a Mac none of `machines`
    /// runs on.
    static func offersThisMac(_ machines: [Machine], localNames: Set<String> = MachineRow.localNames) -> Bool {
        #if os(macOS)
        MachineRow.thisMac(machines, names: localNames) == nil
        #else
        false
        #endif
    }
}

/// Hub › Add: “What are you adding?”, then the one step for the choice, with Back to the
/// choices. A phone signs in nearby or by QR code; a browser by the code its page shows; a
/// computer is Add machine's install and approval.
// screen: add
struct AddSheet: View {
    let fleet: Fleet
    let present: (AppSheet) -> Void
    let drafted: (Draft) -> Void
    @State private var step: AddChoice?

    init(fleet: Fleet, start: AddChoice? = nil, present: @escaping (AppSheet) -> Void,
         drafted: @escaping (Draft) -> Void) {
        self.fleet = fleet
        self.present = present
        self.drafted = drafted
        _step = State(initialValue: start)
    }

    var body: some View {
        // A machine's link copied while the sheet is open is for the computer step.
        steps.onChange(of: fleet.openedClaim, initial: true) {
            if fleet.openedClaim != nil { step = .computer }
        }
    }

    @ViewBuilder private var steps: some View {
        switch step {
        case nil:
            AddChooser(thisMac: AddChoice.offersThisMac(fleet.machines), canShare: fleet.canShare) { step = $0 }
        case .phone?:
            AddPhoneStep(fleet: fleet) { step = nil }
        case .browser?:
            AddBrowserStep(fleet: fleet, present: present) { step = nil }
        case .computer?:
            AddMachineSheet(fleet: fleet, thisMac: AddChoice.offersThisMac(fleet.machines),
                            back: { step = nil }, present: present, drafted: drafted)
        }
    }
}

/// “What are you adding?”: a row per `AddChoice`, its mark grey, its title and line, a chevron.
struct AddChooser: View {
    /// Whether this Mac can be added as a computer to run agents.
    var thisMac = false
    /// Whether this device can sign another in as you (`Fleet.canShare`).
    var canShare = true
    let pick: (AddChoice) -> Void
    @Environment(\.dismiss) private var dismiss
    @Environment(\.touchLayout) private var touch

    static let title = "Add to herder"
    static let question = "What are you adding?"

    var body: some View {
        // On iPhone the sheet's × closes it: no footer.
        if touch {
            SheetScaffold(title: Self.title, subtitle: Self.question, height: 340) { rows } footer: { EmptyView() }
        } else {
            SheetScaffold(title: Self.title, subtitle: Self.question, height: 340) {
                rows
            } footer: {
                Spacer()
                AddButton(title: "Cancel") { dismiss() }
            }
        }
    }

    private var rows: some View {
        SettingsGroup {
            ForEach(Array(AddChoice.allCases.enumerated()), id: \.element) { index, choice in
                if index > 0 { RowDivider() }
                let off = choice.signsInAsYou && !canShare
                AddChoiceRow(symbol: choice.symbol, title: choice.title(touch: touch),
                             subtitle: off ? Self.needsPasskey : choice.subtitle(thisMac: thisMac)) {
                    pick(choice)
                }
                .disabled(off)
                .accessibilityIdentifier(choice.identifier)
            }
        }
    }

    /// A phone's and a browser's line while this device can't sign them in as you.
    static let needsPasskey = "Sign in to a machine with your passkey first"
}

/// A choice's row: its mark in grey, its title and line, and a chevron.
private struct AddChoiceRow: View {
    let symbol: String
    let title: String
    let subtitle: String
    let action: () -> Void
    @Environment(\.isEnabled) private var enabled

    var body: some View {
        Button(action: action) {
            HStack(spacing: Space.p12) {
                Image(systemName: symbol)
                    .font(.title3)
                    .foregroundStyle(Theme.secondary)
                    .frame(width: 28)
                VStack(alignment: .leading, spacing: Space.p2) {
                    Text(title).font(Theme.label).foregroundStyle(Theme.text)
                    Text(subtitle).font(Theme.meta).foregroundStyle(Theme.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
                Spacer(minLength: Space.p8)
                Image(systemName: "chevron.right").font(.caption.weight(.semibold)).foregroundStyle(Theme.tertiary)
            }
            .padding(.horizontal, Theme.cellPadding)
            .padding(.vertical, Space.p8)
            .frame(minHeight: Theme.tallRowHeight)
            .contentShape(.rect)
            .opacity(enabled ? 1 : 0.5)
        }
        .buttonStyle(.plain)
    }
}

// MARK: - Shared pieces

/// A step's instruction, in body text with its **bold** words.
struct AddStepText: View {
    let text: String

    var body: some View {
        Text(LocalizedStringKey(text))
            .font(Theme.body).foregroundStyle(Theme.text)
            .fixedSize(horizontal: false, vertical: true)
    }
}

/// A quieter line under a step: what to expect, or what to check.
struct AddNote: View {
    let text: String

    var body: some View {
        Text(LocalizedStringKey(text))
            .font(Theme.meta).foregroundStyle(Theme.secondary)
            .fixedSize(horizontal: false, vertical: true)
    }
}

/// A spinner and what this device waits for.
struct AddWaiting: View {
    let text: String

    var body: some View {
        HStack(spacing: Space.p8) {
            ProgressView().controlSize(.small)
            Text(text).font(Theme.body).foregroundStyle(Theme.secondary)
                .fixedSize(horizontal: false, vertical: true)
        }
    }
}

/// A line with its mark: ✓ for what now works, ⚠ for what stands in the way.
struct AddCheck: View {
    enum Kind { case done, warning }
    let kind: Kind
    let text: String

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: Space.p8) {
            Image(systemName: kind == .done ? "checkmark.circle" : "exclamationmark.circle")
                .foregroundStyle(kind == .done ? Theme.success : Theme.attention)
            Text(LocalizedStringKey(text)).font(Theme.body).foregroundStyle(Theme.text)
                .fixedSize(horizontal: false, vertical: true)
        }
    }
}

/// A footer's button of a step: full width on iPhone, its title's width on the Mac.
struct AddButton: View {
    let title: String
    var symbol: String?
    var primary = false
    let action: () async -> Void
    @State private var running = false
    @Environment(\.touchLayout) private var touch

    var body: some View {
        Button {
            running = true
            Task {
                await action()
                running = false
            }
        } label: {
            HStack(spacing: Space.p6) {
                if running {
                    ProgressView().controlSize(.small).tint(primary ? Theme.onAccent : Theme.text)
                } else if let symbol {
                    Image(systemName: symbol)
                }
                Text(title)
            }
            .frame(maxWidth: touch ? .infinity : nil)
        }
        .buttonStyle(HerderButtonStyle(primary ? .primary : .secondary))
        .controlSize(touch ? .large : .regular)
        .fixedSize(horizontal: !touch, vertical: false)
        .disabled(running)
    }
}

/// A link-like button in a footer or under a step: "Show a QR code instead".
struct AddLink: View {
    let title: String
    let action: () -> Void

    var body: some View {
        Button(title, action: action)
            .buttonStyle(.plain)
            .font(Theme.body)
            .foregroundStyle(Theme.accent)
    }
}

/// What the new device signed in to: "Signed in to home-hub and its 3 machines".
func signedInLine(hub: String?, machines: Int) -> String {
    let others = machines == 1 ? "1 machine" : "\(machines) machines"
    guard let hub else { return "Signed in to your \(others)" }
    return machines == 0 ? "Signed in to \(hub)" : "Signed in to \(hub) and its \(others)"
}

extension Fleet {
    /// The hub a new device signs in through, and how many other machines it reaches.
    var addSummary: (hub: String?, machines: Int) {
        let hub = FleetReach.hub(among: machines)
        return (hub?.name, machines.filter { $0.hostId != hub?.hostId }.count)
    }
}

// MARK: - Phone

/// Add › Your iPhone or iPad: on the new phone, Set up from my other device, whose request
/// shows here (`NearbyApproval`); or, the way round, the `herder://fleet` QR code it scans.
/// It ends once the phone shows among your devices, which is checked while the sheet is open.
// screen: add-device
struct AddPhoneStep: View {
    let fleet: Fleet
    let back: () -> Void
    @Environment(\.nearbyApproval) private var nearby
    @State private var showsCode = false
    @State private var link: Result<FleetLink, Error>?
    @State private var people: FleetPeople
    @State private var joined: String?

    init(fleet: Fleet, back: @escaping () -> Void) {
        self.fleet = fleet
        self.back = back
        _people = State(initialValue: FleetPeople(fleet: fleet))
    }

    var body: some View {
        let summary = fleet.addSummary
        AddPhoneView(nearby: nearby, showsCode: showsCode || nearby == nil, link: link, joined: joined,
                     signedIn: signedInLine(hub: summary.hub, machines: summary.machines),
                     back: back, showCode: { showsCode = true }, addAnother: back)
            .task {
                do { link = .success(try await fleet.client.share()) } catch { link = .failure(error) }
            }
            .task { await watchDevices() }
            .onAppear { nearby?.forgive() }
            .onDisappear { nearby?.resume() }
    }

    /// Asks your machines for your devices every few seconds until one that was not there when
    /// the sheet opened shows: the new phone, signed in.
    private func watchDevices() async {
        var known: Set<String>?
        while !Task.isCancelled && joined == nil {
            await people.reload(fleet.machines)
            if let devices = people.directory(fleet.machines)?.devices {
                if let known {
                    joined = AddPhone.joined(devices, known: known)
                } else {
                    known = Set(devices.map(\.id))
                }
            }
            try? await Task.sleep(for: .seconds(3))
        }
    }
}

/// The phone step's words.
enum AddPhone {
    /// The new device, as the step names it: on the Mac, your phone; on iPhone or iPad
    /// (`touch`), the other one.
    static func other(touch: Bool) -> String { touch ? "your other iPhone or iPad" : "your phone" }

    /// "On your phone, open herder and tap **Set up from my other device**."
    static func nearbyStep(touch: Bool) -> String {
        "On \(other(touch: touch)), open herder and tap **Set up from my other device**."
    }

    /// The QR code's one instruction.
    static func codeStep(touch: Bool) -> String {
        "On \(other(touch: touch)), open herder, tap **Use a QR code or link instead**, then **Scan**."
    }

    /// The name of a device of `devices` not among `known`, which signed in since: a phone or
    /// a Mac, never a terminal. Nil while there is none.
    static func joined(_ devices: [Directory.Device], known: Set<String>) -> String? {
        devices.first { !known.contains($0.id) && $0.kind != .terminal }?.title
    }

    /// How long the QR code works, and that the phone still asks for your passkey: "Works for
    /// the next 15 minutes." from the first hub pass to run out; nothing of time without one.
    static func lasts(_ expiresAt: Date?, now: Date) -> String {
        let passkey = "Your phone still asks for your passkey."
        guard let expiresAt else { return passkey }
        let minutes = Int((expiresAt.timeIntervalSince(now) / 60).rounded(.up))
        switch minutes {
        case ...0: return "This code no longer reaches your hub. Go back and open it again for a new one."
        case 1: return "Works for the next minute. \(passkey)"
        default: return "Works for the next \(minutes) minutes. \(passkey)"
        }
    }

    /// When the link stops reaching your hub: the first of its machines' hub passes to run
    /// out; nil for a link with none.
    static func expiresAt(_ link: FleetLink) -> Date? {
        link.machines.compactMap { $0.pass?.relay.flatMap { Timestamp.date($0.expiresAt) } }.min()
    }
}

/// The phone step on values alone, so it can be drawn without a fleet.
struct AddPhoneView: View {
    /// Listening for the new device nearby; nil where there is none, which shows the QR code.
    let nearby: NearbyApproval?
    let showsCode: Bool
    let link: Result<FleetLink, Error>?
    /// The new device's name, once it shows among your devices.
    let joined: String?
    /// What it signed in to (`signedInLine`).
    let signedIn: String
    var biometry = Biometry.name
    var device = FleetJoin.device
    /// The clock the QR code's time counts down on; the live one when absent.
    var now: Date?
    let back: () -> Void
    let showCode: () -> Void
    let addAnother: () -> Void
    @Environment(\.dismiss) private var dismiss
    @Environment(\.touchLayout) private var touch

    var body: some View {
        // On iPhone the QR code is the step, with nothing to press under it.
        if touch && showsCode && joined == nil && request == nil {
            scaffold { EmptyView() }
        } else {
            scaffold { footer }
        }
    }

    private func scaffold<Footer: View>(@ViewBuilder footer: () -> Footer) -> some View {
        SheetScaffold(title: joined.map { "\($0) is signed in" } ?? AddChoice.phone.heading(touch: touch),
                      height: touch ? 600 : 420, back: joined == nil ? back : nil) {
            if joined != nil {
                AddCheck(kind: .done, text: signedIn)
            } else if let request {
                found(request)
            } else if showsCode {
                code
            } else {
                AddStepText(text: AddPhone.nearbyStep(touch: touch))
                if let nearby { NearbyStatus(approval: nearby, touch: touch) }
            }
        } footer: {
            footer()
        }
    }

    /// The nearby request asking now.
    private var request: NearbyRequest? {
        guard let nearby else { return nil }
        switch nearby.state {
        case .asking(let request), .approving(let request): return request
        default: return nil
        }
    }

    @ViewBuilder private func found(_ request: NearbyRequest) -> some View {
        AddStepText(text: "**\(request.name)** wants to join.")
        VStack(alignment: .leading, spacing: Space.p8) {
            AddNote(text: "Check that it shows the same digits:")
            Text(request.code)
                .font(.system(.title, design: .monospaced).weight(.semibold))
                .foregroundStyle(Theme.text)
                .accessibilityIdentifier("nearby-code")
        }
        if let problem = nearby?.problem {
            Text(problem).font(Theme.meta).foregroundStyle(Theme.failure)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    @ViewBuilder private var code: some View {
        switch link {
        case .success(let link)?:
            if let image = QRCode.image(fleetLinkToString(link: link)) {
                if touch {
                    AddStepText(text: AddPhone.codeStep(touch: true))
                    qr(image).frame(maxWidth: .infinity)
                    VStack(alignment: .leading, spacing: Space.p8) {
                        AddNote(text: AddPhone.lasts(AddPhone.expiresAt(link), now: now ?? .now))
                        AddWaiting(text: "Waiting for your other device…")
                    }
                } else {
                    HStack(alignment: .top, spacing: Space.p16) {
                        qr(image)
                        VStack(alignment: .leading, spacing: Space.p8) { codeText(link) }
                    }
                }
            }
        case .failure(let error)?:
            Callout(.danger, title: "Couldn’t make the QR code", message: describe(error))
        case nil:
            ProgressView().frame(maxWidth: .infinity, minHeight: 120)
        }
    }

    @ViewBuilder private func codeText(_ link: FleetLink) -> some View {
        AddStepText(text: AddPhone.codeStep(touch: false))
        AddNote(text: AddPhone.lasts(AddPhone.expiresAt(link), now: now ?? .now))
        AddWaiting(text: "Waiting for your phone…")
    }

    private func qr(_ image: CGImage) -> some View {
        Image(decorative: image, scale: 1)
            .interpolation(.none)
            .resizable()
            .frame(width: 128, height: 128)
            .padding(Space.p8)
            .background(.white, in: .rect(cornerRadius: Radius.md))
            .accessibilityLabel("QR code for your phone to scan")
            .accessibilityIdentifier("add-phone-qr")
    }

    @ViewBuilder private var footer: some View {
        if joined != nil {
            if !touch { Spacer() }
            AddButton(title: "Add Another") { addAnother() }
            AddButton(title: "Done", primary: true) { dismiss() }
                .keyboardShortcut(.defaultAction)
        } else if request != nil, let nearby {
            if !touch { Spacer() }
            AddButton(title: "Not Now") { nearby.notNow() }
                .accessibilityIdentifier("nearby-not-now")
            AddButton(title: touch ? "Approve with \(biometry)" : "Approve…", primary: true) {
                await nearby.approve()
            }
            .keyboardShortcut(.defaultAction)
            .accessibilityIdentifier("nearby-approve")
        } else if touch {
            if !showsCode {
                AddButton(title: "Show a QR Code Instead") { showCode() }
                    .accessibilityIdentifier("add-phone-show-code")
            }
        } else {
            if !showsCode {
                AddLink(title: "Show a QR code instead", action: showCode)
                    .accessibilityIdentifier("add-phone-show-code")
            }
            Spacer()
            AddButton(title: "Cancel") { dismiss() }
        }
    }
}

/// Where looking for the new device nearby stands, while no request asks: looking, connecting
/// to one found, that it went away or was sent the link, or why it could not look.
private struct NearbyStatus: View {
    let approval: NearbyApproval
    let touch: Bool

    var body: some View {
        switch approval.state {
        case .off, .listening:
            AddWaiting(text: touch ? "Looking for it nearby…" : "Looking for it nearby. Keep it close to this Mac.")
                .accessibilityIdentifier("nearby-listening")
        case .connecting(let name):
            AddWaiting(text: "Found \(name), connecting…")
                .accessibilityIdentifier("nearby-connecting")
        case .sent(let name):
            AddWaiting(text: "\(name) is signing in with your passkey…")
        case .dropped(let name):
            AddCheck(kind: .warning, text: "Lost \(name) before it finished. On \(name), tap Set up from my other device again.")
                .accessibilityIdentifier("nearby-dropped")
        case .failed(let why):
            Callout(tone: .danger, title: "Couldn’t look for devices nearby", message: why) {
                Button("Try again") { approval.retry() }
                    .accessibilityIdentifier("nearby-retry")
            }
        case .asking, .approving:
            EmptyView()
        }
    }
}

// MARK: - Browser

/// Signing in a browser by the code its page shows: typed (or scanned on iPhone, from the
/// page's `herder://login` QR code), looked up on your hub once whole, then approved with your
/// passkey. Case and separators are ignored, as the hub ignores them.
@MainActor @Observable
final class BrowserSignIn {
    enum State: Equatable {
        /// Not a whole code yet.
        case typing
        case lookingUp
        /// A browser waits with it: what it calls itself, from where and since when.
        case found(ApprovalRequest)
        /// No browser waits with it.
        case missing
        /// It couldn't be looked up: why.
        case failed(String)
        case approving(ApprovalRequest)
        case approved(ApprovalRequest)
    }

    /// Looks a code up on your hub: the waiting login, or `NoBrowserWaiting`.
    typealias LookUp = @MainActor (String) async throws -> ApprovalRequest
    /// Approves a waiting login with your passkey.
    typealias Approve = @MainActor (ApprovalRequest) async throws -> Void

    struct NoBrowserWaiting: Error {}

    private(set) var state = State.typing
    /// Why approving failed, under the details; nil before.
    private(set) var problem: String?
    var code = "" {
        didSet { if code != oldValue { typed() } }
    }
    private let find: LookUp
    private let approver: Approve
    private var lookup: Task<Void, Never>?

    init(lookUp: @escaping LookUp, approve: @escaping Approve) {
        find = lookUp
        approver = approve
    }

    /// The code as the hub keys it, upper case without separators, once it is whole (six
    /// characters, `XXX-XXX`); nil before.
    nonisolated static func normalized(_ text: String) -> String? {
        let code = String(text.uppercased().unicodeScalars.filter { $0.isASCII && CharacterSet.alphanumerics.contains($0) })
        return code.count == length ? code : nil
    }

    /// A login code's characters, as its page shows them in two halves.
    nonisolated static let length = 6

    /// Looks the code up once whole; a change while one is looked up starts again.
    private func typed() {
        lookup?.cancel()
        problem = nil
        guard let whole = Self.normalized(code) else {
            state = .typing
            return
        }
        state = .lookingUp
        lookup = Task { await lookUp(whole) }
    }

    private func lookUp(_ code: String) async {
        do {
            let request = try await find(code)
            guard !Task.isCancelled else { return }
            state = .found(request)
        } catch is NoBrowserWaiting {
            guard !Task.isCancelled else { return }
            state = .missing
        } catch {
            guard !Task.isCancelled else { return }
            state = .failed(describe(error))
        }
    }

    /// Waits for the look-up under way, if any.
    func settled() async {
        await lookup?.value
    }

    /// Approves the browser found, with your passkey. Closing the passkey prompt leaves it to
    /// approve again; a failure says why under it.
    /// Whether a passkey approval is under way; the code can't change meanwhile.
    var approving: Bool {
        if case .approving = state { return true }
        return false
    }

    func approve() async {
        guard case .found(let request) = state else { return }
        problem = nil
        state = .approving(request)
        do {
            try await approver(request)
            guard state == .approving(request) else { return }
            state = .approved(request)
        } catch {
            guard state == .approving(request) else { return }
            state = .found(request)
            if !isCancelled(error) { problem = describe(error) }
        }
    }
}

/// The browser step's words.
enum AddBrowser {
    /// The step, with the code to enter or, on iPhone or iPad (`touch`), scan.
    static func step(touch: Bool) -> String {
        "On that computer, open **\(WebApp.address)** and click **Sign in**. "
            + (touch ? "Scan its QR code, or type its code." : "Enter the code it shows:")
    }

    static let missing = "No browser is waiting with this code. Check it, or click Sign in again in the browser for a new one."

    static let onlyYours = "Approve only a sign-in you just started yourself."

    /// Which computers' browsers reach the hub today: those that run herder linked to it, this
    /// Mac first when it is one, as the Linux app says it. "Browsers on this Mac, build-box and studio-mac reach home-hub:
    /// they run herder. On any other computer, install herder first."
    static func reach(hub: String?, machines: [String], thisMac: Bool) -> String {
        let names = (thisMac ? ["this Mac"] : []) + machines
        let hub = hub ?? "your hub"
        guard !names.isEmpty else {
            return "A browser reaches \(hub) only on a computer that runs herder. Install herder there first."
        }
        let they = names.count == 1 ? "it runs" : "they run"
        return "Browsers on \(FleetJoin.list(names)) reach \(hub): \(they) herder. On any other computer, install herder first."
    }

    /// The sign-in link for a browser on a computer without herder, `https://app.herder.sh/
    /// #join=` and the `herder://fleet` link percent-encoded, which the web app opens without
    /// pasting; nil unless the link's hub (any machine, with no hub) has a `wss://` address a
    /// browser reaches.
    static func signInLink(_ link: FleetLink) -> String? {
        let hubs = link.machines.filter { $0.pass != nil }
        guard (hubs.isEmpty ? link.machines : hubs).contains(where: { $0.hosts.contains { $0.hasPrefix("wss://") } })
        else { return nil }
        var unreserved = CharacterSet.alphanumerics
        unreserved.insert(charactersIn: "-._~")
        let text = fleetLinkToString(link: link)
        guard let encoded = text.addingPercentEncoding(withAllowedCharacters: unreserved) else { return nil }
        return "https://\(WebApp.address)/#join=\(encoded)"
    }

    /// "12 seconds ago", "3 minutes ago": when the browser asked.
    static func asked(_ startedAt: String, now: Date) -> String {
        guard let date = Timestamp.date(startedAt) else { return startedAt }
        let seconds = max(0, Int(now.timeIntervalSince(date)))
        switch seconds {
        case ..<5: return "Just now"
        case ..<60: return "\(seconds) seconds ago"
        case ..<120: return "A minute ago"
        default: return "\(seconds / 60) minutes ago"
        }
    }
}

extension Fleet {
    /// The browser waiting to sign in with `code` (`start_login`) on your hub, as it tells of
    /// it; on the other connected machines when there is no hub. A machine too old to tell
    /// which device waits is passed over. Throws `NoBrowserWaiting` when none waits with it.
    func waitingBrowser(code: String) async throws -> ApprovalRequest {
        let connected = machines.filter { $0.connection == .connected }
        let hubs = connected.filter(\.isHub)
        var failure: Error?
        for machine in hubs.isEmpty ? connected : hubs {
            let request = ApprovalRequest(kind: .login, name: machine.name, code: code,
                                          fingerprint: machine.fingerprint, hosts: machine.addresses)
            do {
                let found = try await lookedUp(request)
                guard found.login != .untold else { continue }
                return found
            } catch HerderError.Local(let detail) where detail == ApprovalRequest.Login.nothingWaits {
                continue
            } catch {
                // A hub that can't be asked is worth saying, not "nothing waits".
                failure = failure ?? error
            }
        }
        throw failure ?? BrowserSignIn.NoBrowserWaiting()
    }
}

/// Add › A web browser: open app.herder.sh there and enter the code it shows, which is looked
/// up on your hub and approved with your passkey; or, with no herder on that computer, why and
/// a sign-in link when your hub has Remote access.
// screen: add-browser
struct AddBrowserStep: View {
    let fleet: Fleet
    let present: (AppSheet) -> Void
    let back: () -> Void
    @State private var signIn: BrowserSignIn
    @State private var link: FleetLink?
    @State private var noHerder = false
    @State private var scanning = false

    init(fleet: Fleet, present: @escaping (AppSheet) -> Void, back: @escaping () -> Void) {
        self.fleet = fleet
        self.present = present
        self.back = back
        _signIn = State(initialValue: BrowserSignIn(
            lookUp: { try await fleet.waitingBrowser(code: $0) },
            approve: { _ = try await fleet.approve($0, with: passkeyAuthenticator()) }))
    }

    var body: some View {
        #if os(iOS)
        if scanning {
            PairScanner(scanned: { link in
                scanning = false
                take(link)
            }, close: { scanning = false })
            .presentationBackground(Theme.sheet)
        } else {
            step
        }
        #else
        step
        #endif
    }

    private var step: some View {
        let machines = fleet.machines
        let hub = FleetReach.hub(among: machines)
        #if os(macOS)
        let here = MachineRow.thisMac(machines, names: MachineRow.localNames)
        #else
        let here: HostId? = nil
        #endif
        // A browser reaches the hub through herder on its own computer, linked to that hub.
        let syncs = { (hostId: HostId) in hub.map { $0.hosts.contains { $0.hostId == hostId } } ?? true }
        let others = machines.filter { !$0.isHub && $0.hostId != here && syncs($0.hostId) }.map(\.name)
        var view = AddBrowserView(signIn: signIn, hub: hub?.name,
                                  reach: AddBrowser.reach(hub: hub?.name, machines: others,
                                                          thisMac: here.map(syncs) ?? false),
                                  signInLink: link.flatMap(AddBrowser.signInLink),
                                  expiresAt: link.flatMap(AddPhone.expiresAt),
                                  noHerder: $noHerder, back: back, addAnother: back)
        #if os(iOS)
        view.scan = { scanning = true }
        #endif
        return view.task { link = try? await fleet.client.share() }
    }

    /// A scanned link: a browser's `herder://login` gives its code; any other link opens its
    /// own sheet.
    private func take(_ link: PairLink) {
        if case .approve(let request) = link, request.kind == .login {
            signIn.code = request.code
        } else {
            present(link.sheet)
        }
    }
}

/// The browser step on values alone, so it can be drawn without a fleet.
struct AddBrowserView: View {
    @Bindable var signIn: BrowserSignIn
    /// The hub's name, as the step names it; nil with none.
    let hub: String?
    /// Which computers' browsers reach the hub (`AddBrowser.reach`).
    let reach: String
    /// A sign-in link for a browser anywhere, when the hub has Remote access.
    let signInLink: String?
    let expiresAt: Date?
    @Binding var noHerder: Bool
    /// Opens the camera, on iPhone.
    var scan: (() -> Void)?
    var biometry = Biometry.name
    var now: Date?
    let back: () -> Void
    let addAnother: () -> Void
    @Environment(\.dismiss) private var dismiss
    @Environment(\.touchLayout) private var touch

    var body: some View {
        if noHerder {
            SheetScaffold(title: "No herder on that computer", height: 360, back: { noHerder = false }) {
                withoutHerder
            } footer: {
                if !touch { Spacer() }
                AddButton(title: "Close", primary: true) { dismiss() }
            }
        } else if case .approved(let request) = signIn.state {
            SheetScaffold(title: "\(Self.client(request)) is signed in", height: 300) {
                AddCheck(kind: .done, text: hub.map { "Signed in to \($0)" } ?? "Signed in")
            } footer: {
                if !touch { Spacer() }
                AddButton(title: "Add Another") { addAnother() }
                AddButton(title: "Done", primary: true) { dismiss() }
                    .keyboardShortcut(.defaultAction)
            }
        } else {
            SheetScaffold(title: AddChoice.browser.heading(touch: touch), height: touch ? 560 : 440, back: back) {
                AddStepText(text: AddBrowser.step(touch: touch))
                CodeField(code: $signIn.code)
                    .disabled(signIn.approving)
                details
            } footer: {
                footer
            }
        }
    }

    /// What the code found, or why it found nothing; under a code not yet whole, which
    /// computers' browsers reach the hub.
    @ViewBuilder private var details: some View {
        switch signIn.state {
        case .typing:
            AddNote(text: reach)
            if touch {
                AddLink(title: "No herder on that computer?") { noHerder = true }
            }
        case .lookingUp:
            AddWaiting(text: "Looking it up…")
        case .found(let request), .approving(let request):
            Rectangle().fill(Theme.stroke).frame(height: 1)
            VStack(alignment: .leading, spacing: Space.p8) {
                Grid(alignment: .leading, horizontalSpacing: Space.p16, verticalSpacing: Space.p6) {
                    fact("Browser", Self.client(request))
                    if let from = request.thisComputer?.origin {
                        fact("From", "A page that says it is \(from)")
                    }
                    if case .known(_, _, _, let startedAt, _, _)? = request.login {
                        fact("Asked", AddBrowser.asked(startedAt, now: now ?? .now))
                    }
                }
                AddNote(text: AddBrowser.onlyYours)
                if let problem = signIn.problem {
                    Text(problem).font(Theme.meta).foregroundStyle(Theme.failure)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
        case .missing:
            AddCheck(kind: .warning, text: AddBrowser.missing)
        case .failed(let why):
            AddCheck(kind: .warning, text: why)
        case .approved:
            EmptyView()
        }
    }

    @ViewBuilder private var footer: some View {
        switch signIn.state {
        case .found, .approving:
            if !touch {
                Spacer()
                AddButton(title: "Cancel") { dismiss() }
            }
            AddButton(title: touch ? "Approve with \(biometry)" : "Approve…", primary: true) {
                await signIn.approve()
            }
            .keyboardShortcut(.defaultAction)
            .accessibilityIdentifier("add-browser-approve")
        default:
            if touch {
                if let scan {
                    AddButton(title: "Scan the Code", symbol: "camera") { scan() }
                        .accessibilityIdentifier("add-browser-scan")
                }
            } else {
                AddLink(title: "No herder on that computer?") { noHerder = true }
                    .accessibilityIdentifier("add-browser-no-herder")
                Spacer()
                AddButton(title: "Cancel") { dismiss() }
            }
        }
    }

    /// Why a browser on a computer without herder can't reach the hub, and what to do; with a
    /// sign-in link when the hub has Remote access.
    @ViewBuilder private var withoutHerder: some View {
        let hub = hub ?? "Your hub"
        if let signInLink {
            AddStepText(text: "Open this link in the browser on that computer. It signs in with your passkey; nothing to paste.")
            HStack(spacing: Space.p8) {
                DeviceLinkButtons(link: signInLink)
            }
            if let expiresAt {
                AddNote(text: AddPhone.lasts(expiresAt, now: now ?? .now)
                    .replacing(" Your phone still asks for your passkey.", with: ""))
            }
        } else {
            AddStepText(text: "\(hub) is on your home network only, so a browser reaches it only through herder on its own computer.")
            AddStepText(text: "Install herder on that computer and sign it in, then open **\(WebApp.address)** there.")
            AddNote(text: "Or turn on Remote access for \(hub), then send that browser a sign-in link.")
        }
    }

    /// A fact of the browser, its name in grey before it.
    private func fact(_ name: String, _ value: String) -> some View {
        GridRow {
            Text(name).font(Theme.body).foregroundStyle(Theme.secondary)
            Text(value).font(Theme.body).foregroundStyle(Theme.text)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    /// What the browser calls itself: "Chrome on macOS".
    static func client(_ request: ApprovalRequest) -> String {
        guard case .known(let client, _, _, _, _, _)? = request.login, !client.isEmpty else { return "The browser" }
        return client
    }
}

/// The code a browser shows, typed: large, in a monospaced face, capitalised as typed.
private struct CodeField: View {
    @Binding var code: String

    var body: some View {
        TextField("XXX-XXX", text: $code)
            .textFieldStyle(.plain)
            .font(.system(.title2, design: .monospaced).weight(.medium))
            .foregroundStyle(Theme.text)
            .autocorrectionDisabled()
            #if os(iOS)
            .textInputAutocapitalization(.characters)
            #endif
            .padding(.horizontal, Space.p12)
            .frame(minHeight: 48)
            .surface(radius: Radius.md, border: Theme.strokeStrong)
            .accessibilityLabel("The browser’s code")
            .accessibilityIdentifier("add-browser-code")
    }
}

/// Copy Link, and on iPhone Share… through the system's share sheet.
struct DeviceLinkButtons: View {
    let link: String
    @State private var copied = false

    var body: some View {
        AddButton(title: copied ? "Copied" : "Copy Link", symbol: "doc.on.doc") {
            Clipboard.string = link
            copied = true
        }
        .accessibilityIdentifier("add-browser-copy")
        .task(id: copied) {
            guard copied else { return }
            try? await Task.sleep(for: .seconds(1.5))
            copied = false
        }
        #if os(iOS)
        if let url = URL(string: link) {
            ShareLink(item: url) {
                Label("Share…", systemImage: "square.and.arrow.up")
                    .frame(maxWidth: .infinity)
            }
            .buttonStyle(.secondary)
            .controlSize(.large)
            .accessibilityIdentifier("add-browser-share")
        }
        #endif
    }
}
