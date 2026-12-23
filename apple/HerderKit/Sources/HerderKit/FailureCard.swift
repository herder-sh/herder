import Herder
import SwiftUI

/// A failed turn, or the same failure repeated with no turn completed between: while it stands
/// the transcript shows it as a card with its fix, and once it is over, as a quiet line.
struct Failure: Hashable {
    enum Resolution: Hashable {
        /// A later turn completed.
        case resumed
        /// A later turn started; the failure folds back in if that turn fails the same way.
        case retried
        /// The user closed the card.
        case dismissed
        /// The account was logged in again, and what it held runs.
        case signedIn
        /// The session moved to another account or provider.
        case switched
        /// A different failure came after it.
        case superseded
    }

    /// The first failure's event, which the card keeps as it repeats.
    let id: UInt64
    /// The last turn that failed this way.
    var turnId: TurnId
    let error: TurnError
    /// How many turns failed this way in a row.
    var count = 1
    /// What the last of those turns was asked, to send again.
    var prompt: String?
    /// The provider and account the turn failed on.
    let provider: Provider?
    let accountId: AccountId?
    var resolution: Resolution?

    /// Whether `error` is this failure again: of the same class, saying the same in a line.
    func repeats(_ error: TurnError) -> Bool {
        error.class == self.error.class && TurnFailure.summary(error) == TurnFailure.summary(self.error)
    }

    /// The quiet line the failure reads as once it is over, "×N" when it repeated.
    var line: String {
        let text = switch (error.class, resolution) {
        case (.auth, .signedIn), (.auth, .resumed): "Signed in again · resumed"
        case (_, .switched): "Turn failed: \(TurnFailure.summary(error)) · continued on another account"
        case (_, .retried): "Turn failed: \(TurnFailure.summary(error)) · retried"
        default: "Turn failed: \(TurnFailure.summary(error))"
        }
        return count > 1 ? "\(text) ×\(count)" : text
    }
}

/// What a standing failure's card says and offers, from the failure and where the session is.
struct FailureCard: Equatable {
    enum Kind: Equatable { case auth, limit, problem }

    enum Action: Equatable {
        /// Logs the account in again, as an Activity job.
        case signIn
        /// Moves the session to the provider's account with the most room.
        case continueOn(AccountId, label: String)
        /// The machine runs the turn again once the limit resets.
        case wait(until: Date)
        /// Sends the failed turn's prompt again.
        case retry
        /// Shows the error as the provider said it.
        case details
    }

    /// Where the session stands, as far as the card goes.
    struct Context {
        var status: SessionStatus
        /// When the machine runs the turn again, while it waits for a limit to reset.
        var retryAt: Date?
        /// How many messages wait for the account to work again.
        var held = 0
        /// The accounts on the session's machine.
        var accounts: [Account] = []
        var machine: String
        /// Whether the user may log an account in, which takes a terminal: owners only.
        var canSignIn: Bool
    }

    let kind: Kind
    let title: String
    let message: String
    let actions: [Action]

    init(_ failure: Failure, _ context: Context) {
        let provider = failure.provider.map(ModelCatalog.providerName) ?? "The provider"
        let account = context.accounts.first { $0.accountId == failure.accountId }
        let name = account.map { $0.label.isEmpty ? $0.accountId : $0.label } ?? failure.accountId ?? "its"
        let alternative = Self.alternative(to: failure.accountId, provider: failure.provider, in: context.accounts)
        let other = alternative.map { Action.continueOn($0.accountId, label: $0.label.isEmpty ? $0.accountId : $0.label) }
        // The other account by name, in the message, which wraps: its button only says "Switch account".
        let otherName = alternative.map { $0.label.isEmpty ? $0.accountId : $0.label }
        switch failure.error.class {
        case .auth:
            kind = .auth
            title = "\(provider) signed out the \(name) account on \(context.machine)"
            let held = switch context.held {
            case 0: "Messages you send now wait until the account works again."
            case 1: "Your message is held. It sends as soon as the account works again."
            default: "Your \(context.held) messages are held. They send as soon as the account works again."
            }
            let switchTo = otherName.map { " Or continue on \($0) now." } ?? ""
            message = held + switchTo + (context.canSignIn ? "" : " Ask the machine’s owner to sign it in again.")
            actions = (context.canSignIn ? [.signIn] : []) + [other, .details].compactMap { $0 }
        case .limitReached:
            kind = .limit
            title = "\(provider) usage limit reached on the \(name) account"
            if let at = context.retryAt, context.status == .waitingForCapacity {
                message = "It resets at \(Self.time(at)). Your message sends then"
                    + (otherName.map { ", or continue on \($0) now." } ?? ".")
                actions = [.wait(until: at), other, .details].compactMap { $0 }
            } else {
                let reset = TurnFailure.summary(failure.error).components(separatedBy: " · ").dropFirst().first
                message = (reset.map { "It \($0)." } ?? "It resets later; the provider did not say when.")
                    + (otherName.map { " Or continue on \($0) now." } ?? "")
                actions = [failure.prompt == nil ? nil : .retry, other, .details].compactMap { $0 }
            }
        case .unreachable:
            kind = .problem
            title = "The \(name) account’s endpoint could not be reached"
            message = "Check that the server it points at is running and reachable from \(context.machine)"
                + (otherName.map { ", or continue on \($0)." } ?? ".")
            actions = [failure.prompt == nil ? nil : .retry, other, .details].compactMap { $0 }
        case .transient, .fatal:
            kind = .problem
            title = failure.error.class == .transient ? "The turn failed, for now" : "The turn failed"
            message = Self.firstSentence(TurnFailure.summary(failure.error))
            actions = (failure.prompt == nil ? [] : [.retry]) + [.details]
        }
    }

    /// The provider's other account with the most room: logged in, not used up, a fallback one
    /// only when no other has room.
    static func alternative(to accountId: AccountId?, provider: Provider?, in accounts: [Account]) -> Account? {
        let candidates = accounts.filter { account in
            account.provider == provider && account.accountId != accountId && account.needsLogin == nil
                && busiest(account) < 100
        }
        let rotating = candidates.filter { !$0.fallback }
        return (rotating.isEmpty ? candidates : rotating).min { busiest($0) < busiest($1) }
    }

    private static func busiest(_ account: Account) -> Double {
        account.usage.map(\.usedPercent).max() ?? 0
    }

    /// The text up to its first full stop, with it.
    static func firstSentence(_ text: String) -> String {
        guard let end = text.range(of: ". ") else { return text }
        return String(text[..<end.lowerBound]) + "."
    }

    static func time(_ date: Date) -> String {
        date.formatted(date: Calendar.current.isDateInToday(date) ? .omitted : .abbreviated, time: .shortened)
    }
}

/// A failure in the transcript: a card with its fix while it stands, then a quiet line.
struct FailureBlock: View {
    let failure: Failure
    let fleet: Fleet
    let key: SessionKey
    @AppStorage(AgentChat.activityKey) private var activity = false

    var body: some View {
        if failure.resolution == nil, let model = fleet.session(key), model.state != .archived {
            FailureCardView(failure: failure, card: FailureCard(failure, context(model)), fleet: fleet, key: key)
        } else {
            NoticeLine(notice: Notice(id: failure.id, text: failure.line,
                                      tone: failure.resolution == nil || failure.error.class != .auth ? .error : .info,
                                      detail: failure.error.message))
        }
    }

    private func context(_ model: SessionModel) -> FailureCard.Context {
        let machine = fleet.machines.first { $0.hostId == key.hostId }
        return FailureCard.Context(
            status: model.status, retryAt: model.retryAt,
            held: Transcript.held(model, queue: model.listed(fleet.queue(of: key), activity: activity)).count,
            accounts: machine?.accounts ?? [], machine: fleet.machineName(key.hostId, of: key),
            canSignIn: machine?.role == .owner && machine?.connection == .connected)
    }
}

/// A standing failure's card: what happened, then its fixes as buttons.
// screen: failure-card
struct FailureCardView: View {
    @Environment(\.touchLayout) private var touch
    let failure: Failure
    let card: FailureCard
    let fleet: Fleet
    let key: SessionKey
    @State private var details = false
    /// Waiting for the reset was chosen: the card gives way to a line.
    @State private var waiting = false

    var body: some View {
        if waiting, case .wait(let at)? = card.actions.first(where: { if case .wait = $0 { true } else { false } }) {
            NoticeLine(notice: Notice(id: failure.id, text: "Usage limit reached · sends when it resets at \(FailureCard.time(at))",
                                      tone: .info, detail: failure.error.message))
        } else {
            content
        }
    }

    /// The glyph's colour, the card's only one: danger for a turn that failed, warning for a
    /// signed-out account or a used-up limit, which the user can fix or wait out.
    private var tone: Tone { card.kind == .problem ? .danger : .warning }

    private var content: some View {
        VStack(alignment: .leading, spacing: Space.p12) {
            HStack(alignment: .top, spacing: Space.p12) {
                Image(systemName: card.kind == .limit ? "hourglass" : tone.symbol)
                    .font(.body)
                    .foregroundStyle(tone.foreground)
                    .frame(height: 18)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: Space.p4) {
                    HStack(alignment: .firstTextBaseline, spacing: Space.p6) {
                        Text(card.title).font(Theme.title).foregroundStyle(Theme.text)
                            .fixedSize(horizontal: false, vertical: true)
                        if failure.count > 1 {
                            Text("×\(failure.count)").font(Theme.meta.weight(.semibold)).monospacedDigit()
                                .foregroundStyle(Theme.secondary)
                                .accessibilityLabel("\(failure.count) times")
                        }
                    }
                    // Names (an account's email, a machine) stay whole; the lines wrap at spaces.
                    Text(card.message.unbroken).font(Theme.body).foregroundStyle(Theme.secondary)
                        .accessibilityLabel(card.message)
                        .fixedSize(horizontal: false, vertical: true)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                IconButton(symbol: "xmark", help: "Close; it stays in the transcript as a line") { fleet.dismissFailure(key) }
                    .controlSize(.small)
            }
            // On a touch screen the fixes stack, each as wide as the card; on the Mac they flow.
            Group {
                if touch {
                    VStack(spacing: Space.p8) {
                        ForEach(Array(card.actions.enumerated()), id: \.offset) { _, action in button(action) }
                    }
                } else {
                    FlowLayout(spacing: Space.p8) {
                        ForEach(Array(card.actions.enumerated()), id: \.offset) { _, action in button(action) }
                    }
                    .controlSize(.small)
                }
            }
            .padding(.leading, Space.p32)
            if details {
                TranscriptText(failure.error.message, style: .caption, monospaced: true, color: Theme.secondary)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(Space.p8)
                    .background(.ground, in: .rect(cornerRadius: Radius.sm))
                    .padding(.leading, Space.p32)
            }
            if let refusal = fleet.refusals[key] {
                Text(refusal).font(Theme.meta).foregroundStyle(Theme.failure)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.leading, Space.p32)
            }
        }
        .padding(Space.p12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .surface()
        .accessibilityIdentifier("failure-card")
    }

    @ViewBuilder private func button(_ action: FailureCard.Action) -> some View {
        switch action {
        case .signIn:
            let job = failure.accountId.map { JobKey(hostId: key.hostId, kind: .relogin($0)) }
            let signingIn = job.map { fleet.activity[$0] != nil && fleet.activity.phase($0) != .ended } ?? false
            Button {
                guard let accountId = failure.accountId else { return }
                fleet.relogin(accountId, on: key.hostId)
            } label: {
                wide(signingIn ? "Signing in… See Activity" : "Sign in again")
            }
            .buttonStyle(.primary)
            .disabled(signingIn)
            .help("Logs the account in again in Activity; the held messages send once it works")
        case .continueOn(let accountId, let label):
            Button {
                guard let account = fleet.machines.first(where: { $0.hostId == key.hostId })?
                    .accounts.first(where: { $0.accountId == accountId }) else { return }
                let resend = card.kind == .limit ? failure.prompt : nil
                Task {
                    await fleet.switchSession(key, to: account, model: "")
                    // The switch drops the turn waiting for the reset; it runs on the new account.
                    if let resend, fleet.refusals[key] == nil { await fleet.submit(resend, to: key) }
                }
            } label: {
                // The message names the account whole; a push button holds one short line.
                wide("Switch account")
            }
            .buttonStyle(.secondary)
            .help("Moves this session to the \(label) account")
        case .wait:
            Button { waiting = true } label: { wide("Wait") }
                .buttonStyle(.primary)
                .help("The machine sends the message again once the limit resets")
        case .retry:
            Button {
                guard let prompt = failure.prompt else { return }
                Task { await fleet.submit(prompt, to: key) }
            } label: {
                wide("Retry")
            }
            .buttonStyle(.primary)
        case .details:
            Button { details.toggle() } label: { wide(details ? "Hide details" : "Details") }
                .buttonStyle(.ghost)
        }
    }

    /// A fix's label, as wide as the card on a touch screen.
    private func wide(_ title: String) -> some View {
        Text(title).frame(maxWidth: touch ? .infinity : nil)
    }
}
