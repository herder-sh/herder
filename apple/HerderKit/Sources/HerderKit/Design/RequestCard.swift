import Herder
import SwiftUI

/// An approval or a question, answerable in place with large targets.
// screen: request-card
struct RequestCard: View {
    let request: PendingRequest
    let fleet: Fleet
    /// Shows which session asked, in a row that opens it; off inside that session's own view.
    var showsSession = true
    /// Opens the session from its row beside the list, on iPad and the Mac; `nil` pushes it.
    var open: ((SessionKey) -> Void)? = nil
    /// The session's composer below the card takes the user's own answer, so the card has no
    /// field of its own.
    var answersInComposer = false
    /// One plain line for an approval, saying which session wants to use what, with the
    /// command behind Details: where requests other sessions ask are listed.
    var compact = false
    @State private var answer = ""
    /// The choices ticked on a multi-select question, sent together with Submit.
    @State private var picks = Picks()
    /// The set a `store_secret` or `request_secret` goes to, when the user picked another than
    /// the agent's.
    @State private var storeSet: String?
    /// The value the owner typed for a `request_secret`, until it is stored.
    @State private var secretValue = SecretInput()
    /// Whether a choice was picked and its answer is on its way: out of reach, it waits for
    /// the connection, and a second tap would only send a second answer the machine refuses.
    @State private var answering = false

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            if compact, let ask = request.plainAsk {
                compactApproval(ask)
            } else if let secret = request.secretRequest {
                SecretRequestAsk(
                    request: request, fleet: fleet, secret: secret, picked: $storeSet, value: $secretValue,
                    context: AnyView(VStack(alignment: .leading, spacing: 8) {
                        if showsSession { sessionLink }
                        reasonLines
                    }))
            } else if case .question(let text, let labels, let multiSelect) = request.kind {
                header
                if showsSession { sessionLink }
                questionAsk(QuestionText(text, choices: labels), multiSelect: multiSelect)
            } else {
                header
                if showsSession { sessionLink }
                // A long approval scrolls under the header rather than pushing it out of view.
                ViewThatFits(in: .vertical) {
                    approval
                    ScrollView { approval }.frame(maxHeight: 360)
                }
                // Outside the scroll, so short of room (the keyboard up under a pinned card) the
                // approval's text gives way and Allow and Deny stay, inside the card's border.
                RequestAnswers {
                    ActionButton(title: "Deny", style: .secondary) { await fleet.answer(request, allow: false) }
                    ActionButton(title: "Allow", style: .primary) {
                        if let secret = request.secret {
                            await fleet.storeSecret(request, secret, in: storeSet ?? secret.set)
                        } else {
                            await fleet.answer(request, allow: true)
                        }
                    }
                }
            }
            if let refusal = fleet.refusals[request.session.key] {
                Text(refusal).font(.footnote).foregroundStyle(Theme.failure)
            }
        }
        .requestCard()
        // The next question of a batch starts with nothing ticked.
        .onChange(of: request.requestId) {
            answering = false
            picks = Picks()
            storeSet = nil
            secretValue = SecretInput()
        }
    }

    private func compactApproval(_ ask: (ask: PlainAsk, detail: String?)) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            SessionButton(key: request.session.key, open: open) {
                Self.askLine(title: request.session.title, ask: ask.ask)
                    .font(.subheadline)
                    .foregroundStyle(Theme.text)
                    .multilineTextAlignment(.leading)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .contentShape(.rect)
            }
            .accessibilityHint("Opens the session")
            if let detail = ask.detail {
                DisclosureGroup("Details") {
                    TranscriptText(detail, style: .footnote, monospaced: true)
                        .padding(10)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(Theme.raised, in: .rect(cornerRadius: 8))
                        .padding(.top, 6)
                }
                .font(.footnote)
                .foregroundStyle(Theme.secondary)
            }
            RequestAnswers {
                ActionButton(title: "Deny", style: .secondary) { await fleet.answer(request, allow: false) }
                ActionButton(title: "Allow", style: .primary) { await fleet.answer(request, allow: true) }
            }
        }
    }

    /// "<title> wants to run `command`", the command in monospace; "wants to use <Tool>" for
    /// another tool; "asks to approve <summary>" for a summary that names none.
    static func askLine(title: String, ask: PlainAsk) -> Text {
        let who = Text(title).fontWeight(.semibold)
        return switch ask {
        case .run(let command): Text("\(who) wants to run \(Text(command).font(.subheadline.monospaced()))")
        case .use(let tool): Text("\(who) wants to use \(tool)")
        case .approve(let summary): Text("\(who) asks to approve \(summary)")
        }
    }

    private var header: some View {
        RequestCardHeader(question: request.isQuestion, step: request.step.map { (number: $0.number, of: $0.of) },
                          more: request.more, age: request.age)
    }

    /// What an approval asks; its Allow and Deny are under it, outside its scroll.
    private var approval: some View {
        VStack(alignment: .leading, spacing: 12) {
            switch request.kind {
            case .approval where request.secret != nil:
                if let secret = request.secret {
                    SecretStoreAsk(fleet: fleet, hostId: request.session.key.hostId, secret: secret, picked: $storeSet)
                }
                reasonLines
            case .approval(let summary):
                TranscriptText(summary, style: .footnote, monospaced: true)
                    .padding(10)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(Theme.raised, in: .rect(cornerRadius: 8))
                reasonLines
            case .question:
                // A question is asked by `questionAsk`.
                EmptyView()
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    /// A question as the card asks it: short of room (the keyboard up under a pinned card, a
    /// long transcript, a long question) the text gives way, down to a few lines that scroll, and
    /// the choices, Submit and the answer field stay in full view. Only when the choices alone
    /// overflow do they scroll too, and Submit still stays.
    private func questionAsk(_ question: QuestionText, multiSelect: Bool) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            // Scrolled to its end, where the question itself usually is; the transcript above
            // has it whole too.
            FitsOrScrolls(least: Self.questionLeast, most: 220, anchor: .bottom) {
                MarkdownText(text: question.body)
            }
            reasonLines.fixedSize(horizontal: false, vertical: true)
            if !question.choices.isEmpty {
                // Laid out before the text, so the choices take the room they need first.
                FitsOrScrolls(least: ChoiceButton.height * 2 + 6, most: .infinity) {
                    choiceList(question.choices, multiSelect: multiSelect)
                }
                .layoutPriority(1)
            }
            Group {
                if multiSelect, !question.choices.isEmpty {
                    ActionButton(title: "Submit", style: .primary) {
                        if let answer = picks.answer { await fleet.answer(request, with: answer) }
                    }
                    .disabled(picks.answer == nil)
                    .opacity(picks.answer == nil ? 0.5 : 1)
                    .accessibilityIdentifier("submit-choices")
                }
                if !answersInComposer {
                    answerField
                } else if !question.choices.isEmpty {
                    Label("Or type your own answer below", systemImage: "arrow.down")
                        .font(.footnote)
                        .foregroundStyle(Theme.tertiary)
                }
            }
            .fixedSize(horizontal: false, vertical: true)
            .layoutPriority(2)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    /// The least of the question's text the card shows: about three lines.
    private static let questionLeast: CGFloat = 66

    private func choiceList(_ choices: [QuestionText.Choice], multiSelect: Bool) -> some View {
        VStack(spacing: 6) {
            ForEach(Array(choices.enumerated()), id: \.offset) { index, choice in
                if multiSelect {
                    ChoiceButton(index: index + 1, choice: choice, ticked: picks.ticked.contains(index)) {
                        picks.toggle(index)
                    }
                } else {
                    ChoiceButton(index: index + 1, choice: choice) {
                        guard !answering else { return }
                        answering = true
                        await fleet.answer(request, with: .choice(index: UInt32(index)))
                        answering = false
                    }
                    .disabled(answering)
                    .opacity(answering ? 0.5 : 1)
                }
            }
        }
    }

    /// The user's own answer, sent with Return or the arrow.
    private var answerField: some View {
        HStack(spacing: 8) {
            TextField(labelsEmpty ? "Type an answer…" : "Or type your own answer…", text: $answer)
                .textFieldStyle(.plain)
                .font(.subheadline)
                .submitLabel(.send)
                .onSubmit(sendAnswer)
            Button(action: sendAnswer) {
                Image(systemName: "arrow.up")
                    .font(.caption.weight(.bold))
                    .foregroundStyle(typed.isEmpty ? Theme.tertiary : Theme.onAccent)
                    .frame(width: 24, height: 24)
                    .primaryFill(in: .circle, on: !typed.isEmpty)
            }
            .buttonStyle(.plain)
            .disabled(typed.isEmpty)
            .accessibilityLabel("Send answer")
        }
        .padding(.leading, 12)
        .padding(.trailing, 6)
        .frame(minHeight: ChoiceButton.height)
        .overlay(RoundedRectangle(cornerRadius: Radius.lg).strokeBorder(Theme.stroke))
    }

    private var typed: String { answer.trimmingCharacters(in: .whitespacesAndNewlines) }

    private var labelsEmpty: Bool {
        if case .question(_, let choices, _) = request.kind { return choices.isEmpty }
        return true
    }

    private func sendAnswer() {
        let text = typed
        guard !text.isEmpty else { return }
        Task { await fleet.answer(request, with: .text(text: text)) }
    }

    /// The session that asks, opening it as a session row does.
    private var sessionLink: some View {
        SessionButton(key: request.session.key, open: open) { sessionLine }
    }

    private var sessionLine: some View {
        HStack(spacing: 6) {
            StatusGlyph(state: request.session.state, size: 7)
            Text(request.session.title).foregroundStyle(Theme.text)
            Text("· \(request.session.machine)").foregroundStyle(Theme.tertiary)
            Spacer(minLength: 8)
            Image(systemName: "chevron.right").font(.caption2.weight(.bold)).foregroundStyle(Theme.tertiary)
        }
        .font(.footnote.weight(.medium))
        .lineLimit(1)
        #if os(iOS)
        .frame(minHeight: 44)
        #else
        .frame(minHeight: 28)
        #endif
        .contentShape(.rect)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("request-session")
        .accessibilityHint("Opens the session")
    }

    @ViewBuilder private var reasonLines: some View {
        if let reason = request.reason {
            Label(reason, systemImage: "arrow.turn.up.right")
                .font(.footnote)
                .foregroundStyle(Theme.secondary)
        }
        if let note = request.note {
            Text("The primary says: \(note)").font(.footnote).italic().foregroundStyle(Theme.secondary)
        }
    }
}

/// `content` whole when it fits, else scrolling in at least `least` and at most `most` points.
private struct FitsOrScrolls<Content: View>: View {
    let least: CGFloat
    let most: CGFloat
    /// Where it starts scrolled to.
    var anchor: UnitPoint = .top
    @ViewBuilder let content: Content

    var body: some View {
        ViewThatFits(in: .vertical) {
            content
            ScrollView { content }
                .defaultScrollAnchor(anchor, for: .initialOffset)
                .scrollIndicatorsFlash(onAppear: true)
                .frame(minHeight: least, maxHeight: most)
        }
    }
}

/// The choices ticked on a multi-select question.
struct Picks: Equatable {
    private(set) var ticked: Set<Int> = []

    /// Ticks choice `index`, or unticks it.
    mutating func toggle(_ index: Int) {
        ticked.formSymmetricDifference([index])
    }

    /// The answer of the ticked choices, in the question's order; `nil` while none is ticked.
    var answer: Answer? {
        ticked.isEmpty ? nil : .choices(indices: ticked.sorted().map(UInt32.init))
    }
}

/// "2 of 3" with a dot per question, the answered ones filled.
private struct StepDots: View {
    let number: Int
    let of: Int

    var body: some View {
        HStack(spacing: 6) {
            HStack(spacing: 3) {
                ForEach(1...max(of, 1), id: \.self) { index in
                    Capsule()
                        .fill(index <= number ? Theme.attention : Theme.stroke)
                        .frame(width: index == number ? 12 : 5, height: 5)
                }
            }
            Text("\(number) of \(of)").font(.caption.weight(.semibold).monospacedDigit()).foregroundStyle(Theme.secondary)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Question \(number) of \(of)")
    }
}

/// A question as the card shows it: its text, and its choices with what each means. The Claude
/// adapter writes each choice's description into the text as a `- **label**: description`
/// line; those lines move to their choice, and a label's "(Recommended)" becomes a badge.
struct QuestionText: Equatable {
    struct Choice: Equatable {
        let label: String
        var detail: String?
        var recommended = false
    }

    let body: String
    let choices: [Choice]

    init(_ text: String, choices labels: [String]) {
        var details: [String: String] = [:]
        var lines: [Substring] = []
        for line in text.split(separator: "\n", omittingEmptySubsequences: false) {
            if let match = line.wholeMatch(of: /- \*\*(.+?)\*\*: (.*)/), labels.contains(String(match.output.1)) {
                details[String(match.output.1)] = String(match.output.2)
            } else {
                lines.append(line)
            }
        }
        body = lines.joined(separator: "\n").trimmingCharacters(in: .whitespacesAndNewlines)
        choices = labels.map { label in
            let suffix = " (Recommended)"
            let recommended = label.hasSuffix(suffix)
            return Choice(label: recommended ? String(label.dropLast(suffix.count)) : label,
                          detail: details[label], recommended: recommended)
        }
    }
}

private struct ChoiceButton: View {
    #if os(iOS)
    static let height: CGFloat = 44
    #else
    static let height: CGFloat = 36
    #endif

    let index: Int
    let choice: QuestionText.Choice
    /// Whether a multi-select question's choice is ticked; `nil` for a single choice, which
    /// answers at once.
    var ticked: Bool? = nil
    let action: () async -> Void
    @State private var hovering = false

    var body: some View {
        Button {
            Task { await action() }
        } label: {
            HStack(alignment: .firstTextBaseline, spacing: 10) {
                if let ticked {
                    Image(systemName: ticked ? "checkmark.square.fill" : "square")
                        .font(.body)
                        .foregroundStyle(ticked ? Theme.attention : Theme.tertiary)
                        .alignmentGuide(.firstTextBaseline) { $0[VerticalAlignment.center] + 4 }
                }
                Text("\(index)")
                    .font(.caption.weight(.bold).monospacedDigit())
                    .foregroundStyle(Theme.secondary)
                    .frame(width: 20, height: 20)
                    .background(.ground, in: .rect(cornerRadius: 5))
                    .alignmentGuide(.firstTextBaseline) { $0[VerticalAlignment.center] + 4 }
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: 6) {
                        Text(choice.label).font(.subheadline.weight(.semibold)).foregroundStyle(Theme.text)
                        if choice.recommended {
                            Text("Recommended")
                                .font(.caption.weight(.medium))
                                .foregroundStyle(Theme.secondary)
                        }
                    }
                    if let detail = choice.detail {
                        Text(MarkdownText.inline(detail)).font(.footnote).foregroundStyle(Theme.secondary)
                    }
                }
                .multilineTextAlignment(.leading)
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 8)
            .frame(minHeight: Self.height)
            .background(hovering ? Theme.stroke : Theme.raised, in: .rect(cornerRadius: Radius.lg))
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .onHover { hovering = $0 }
        .accessibilityAddTraits(ticked == true ? .isSelected : [])
    }
}

/// What a plain approval asks, as its compact card says it.
enum PlainAsk: Equatable {
    /// A shell command: "wants to run `npm install`".
    case run(String)
    /// Another tool, by name: "wants to use WebFetch".
    case use(String)
    /// A summary that names no tool, said as it is: "asks to approve Edit files".
    case approve(String)
}

extension PendingRequest {
    /// The tools a summary's `Tool: command` runs a shell command through.
    private static let shells: Set<String> = ["Bash", "Shell", "shell", "exec_command", "run_shell_command"]

    /// A plain approval as its compact card says it, from the summary's `Tool: detail` (Claude)
    /// or `Run command: reason` (Codex), and what is left for Details. `nil` for a question,
    /// and for a secret, whose card asks more.
    var plainAsk: (ask: PlainAsk, detail: String?)? {
        guard case .approval(let summary) = kind, secret == nil, secretRequest == nil else { return nil }
        var head = summary
        var detail: String?
        if let colon = summary.range(of: ": ") {
            head = String(summary[..<colon.lowerBound])
            let rest = summary[colon.upperBound...].trimmingCharacters(in: .whitespaces)
            detail = rest.isEmpty ? nil : rest
        }
        if Self.shells.contains(head), let command = detail { return (.run(command), nil) }
        if head.hasPrefix("Run "), !head.dropFirst(4).isEmpty { return (.run(String(head.dropFirst(4))), detail) }
        if !head.contains(" ") { return (.use(head), detail) }
        return (.approve(head), detail)
    }
}

/// A request card's first line: its glyph in the attention colour, what it is ("Approval
/// needed", "Question") in plain text, where a batch is, then its age. `RequestCard` draws it,
/// and the design gallery with fixture data.
struct RequestCardHeader: View {
    let question: Bool
    var step: (number: Int, of: Int)?
    var more = 0
    let age: String

    var body: some View {
        HStack(spacing: 8) {
            Image(systemName: question ? "questionmark.bubble.fill" : "hand.raised.fill")
                .font(.subheadline.weight(.bold))
                .foregroundStyle(Theme.attention)
            Text(question ? "Question" : "Approval needed")
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(Theme.text)
            if let step {
                StepDots(number: step.number, of: step.of)
            } else if more > 0 {
                Text("+\(more) more").font(.caption.weight(.semibold)).foregroundStyle(Theme.secondary)
            }
            Spacer()
            Text(age).font(.caption).foregroundStyle(Theme.tertiary)
        }
        .fixedSize(horizontal: false, vertical: true)
        .layoutPriority(1)
    }
}

/// A request card's answers (Deny, then Allow): full width on iOS, at the trailing edge on the
/// Mac. Laid out before the card's text, so short of room the text gives way and the answers
/// stay inside the card.
struct RequestAnswers<Content: View>: View {
    @ViewBuilder var content: Content

    var body: some View {
        HStack(spacing: 10) {
            #if os(macOS)
            Spacer(minLength: 0)
            #endif
            content
        }
        .fixedSize(horizontal: false, vertical: true)
        .layoutPriority(1)
    }
}

extension View {
    /// A request card's group: padded, on the card colour with a plain border; what it asks is
    /// in its glyph and title, never a coloured border.
    func requestCard() -> some View {
        padding(14)
            .background(.card, in: .rect(cornerRadius: Radius.lg))
            .overlay(RoundedRectangle(cornerRadius: Radius.lg).strokeBorder(Theme.stroke))
    }
}
