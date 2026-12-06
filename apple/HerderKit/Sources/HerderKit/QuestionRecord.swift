import Herder
import SwiftUI

/// A question the agent asked, as the transcript keeps it: the question with what each choice
/// means, and once answered, the choice picked or the words typed. While it waits, the card
/// above the composer is where it is answered, so this one only says so.
struct QuestionRecord: View {
    let question: AskedQuestion

    var body: some View {
        let text = QuestionText(question.text, choices: question.choices)
        VStack(alignment: .leading, spacing: Space.p12) {
            HStack(spacing: Space.p8) {
                Image(systemName: "questionmark.bubble")
                    .foregroundStyle(waitsForYou ? Theme.attention : Theme.tertiary)
                    .accessibilityHidden(true)
                Text(question.routedTo == .primary ? "Question for the primary session" : "Question")
                    .font(Theme.title).foregroundStyle(Theme.text)
                Spacer(minLength: Space.p8)
                if waitsForYou {
                    Badge(status, tone: .warning)
                } else {
                    Text(status).font(Theme.meta).foregroundStyle(Theme.tertiary)
                }
            }
            if let reason = question.reason {
                Label(reason.text, systemImage: "arrow.turn.up.right").font(Theme.meta).foregroundStyle(Theme.tertiary)
            }
            MarkdownText(text: text.body)
            if question.answer != nil && !text.choices.isEmpty {
                VStack(alignment: .leading, spacing: Space.p8) {
                    ForEach(Array(text.choices.enumerated()), id: \.offset) { index, choice in
                        ChoiceLine(choice: choice, picked: question.picked.contains(index))
                    }
                }
            }
            if case .text(let typed)? = question.answer {
                TranscriptText(typed, style: .subheadline)
                    .padding(.horizontal, Space.p12)
                    .padding(.vertical, Space.p8)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(Theme.raised, in: .rect(cornerRadius: Radius.md))
            }
        }
        .padding(Space.p16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .surface(border: waitsForYou ? Theme.attentionBorder : Theme.stroke)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("question-\(question.id)")
    }

    private var waitsForYou: Bool { question.answer == nil && question.routedTo == .user }

    private var status: String {
        switch question.answeredBy {
        case .user?: "Answered"
        case .primary?: "Answered by the primary"
        case nil: question.routedTo == .user ? "Waiting for you" : "Waiting for the primary"
        }
    }
}

/// One choice of an answered question: the one picked stands out, the others step back.
private struct ChoiceLine: View {
    let choice: QuestionText.Choice
    let picked: Bool

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: Space.p8) {
            Image(systemName: picked ? "checkmark.circle.fill" : "circle")
                .imageScale(.small)
                .foregroundStyle(picked ? Theme.accent : Theme.tertiary)
            VStack(alignment: .leading, spacing: Space.p2) {
                HStack(spacing: Space.p6) {
                    Text(choice.label)
                        .font(picked ? Theme.title : Theme.body)
                        .foregroundStyle(picked ? Theme.text : Theme.secondary)
                    if choice.recommended {
                        Text("Recommended").font(Theme.caption).foregroundStyle(Theme.tertiary)
                    }
                }
                if let detail = choice.detail {
                    Text(MarkdownText.inline(detail)).font(Theme.meta).foregroundStyle(Theme.tertiary)
                }
            }
        }
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(picked ? .isSelected : [])
    }
}
