import Herder
import SwiftUI

/// The open draft's prompt as typed, for its row in the list beside it.
struct TypedPrompt: Equatable {
    var key = ""
    var text = ""
}

/// The rows of the new sessions not in a list yet: those sent and starting, those waiting for the
/// best machine, then the drafts, the newest first. Each of them that `shows`, such as those of
/// the project listed.
struct DraftRows: View {
    let fleet: Fleet
    /// The draft open; a row opens its own here.
    @Binding var draft: Draft?
    var typed = TypedPrompt()
    var drafts: PromptDrafts = .shared
    /// The list's search, which a row's prompt has to match.
    var query = ""
    /// Whether they are rows of a `List`, as on iPhone, rather than above one.
    var listed = false
    let shows: (Draft) -> Bool
    /// How tall the rows are together, above a list.
    @State private var height: CGFloat = 0

    /// A draft's row.
    struct Card: Identifiable, Equatable {
        let draft: Draft
        let text: String
        var attachments = 0
        var id: String { draft.key }
    }

    /// The drafts to list, of those `unsent` and the one `open`: every one that `shows`, where it
    /// was first written, whichever is open. The open one shows before anything is written in it,
    /// at the top, though not once it is among those `sent`, whose own rows stand for it.
    nonisolated static func cards(
        open: Draft?, typed: TypedPrompt, unsent: [PromptDrafts.Content], sent: Set<String>, query: String = "",
        shows: (Draft) -> Bool
    ) -> [Card] {
        var cards = unsent.compactMap { kept -> Card? in
            guard let draft = kept.draft, shows(draft) else { return nil }
            return Card(draft: draft, text: draft.key == typed.key && draft.key == open?.key ? typed.text : kept.text,
                        attachments: kept.images.count + kept.files.count)
        }
        if let open, shows(open), !sent.contains(open.key), !cards.contains(where: { $0.id == open.key }) {
            cards.insert(Card(draft: open, text: open.key == typed.key ? typed.text : ""), at: 0)
        }
        return cards.filter { matches($0.text, query) }
    }

    nonisolated private static func matches(_ prompt: String, _ query: String) -> Bool {
        let query = query.trimmingCharacters(in: .whitespaces)
        return query.isEmpty || prompt.localizedCaseInsensitiveContains(query)
    }

    /// Whether there is no row to show, with no draft open.
    static func isEmpty(in fleet: Fleet, drafts: PromptDrafts = .shared, query: String = "",
                        shows: (Draft) -> Bool) -> Bool {
        !fleet.starting.contains { shows($0.draft) && matches($0.prompt, query) }
            && !fleet.awaited(in: drafts).contains { shows($0.draft) && matches($0.prompt, query) }
            && cards(open: nil, typed: TypedPrompt(), unsent: drafts.unsent, sent: [], query: query, shows: shows).isEmpty
    }

    var body: some View {
        if listed {
            rows
        } else {
            // Above the list, so many scroll on their own and leave its sessions room below.
            ScrollView {
                VStack(spacing: 0) { rows }
                    .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { height = $0 }
            }
            .frame(height: min(height, 260))
            .scrollBounceBehavior(.basedOnSize)
        }
    }

    @ViewBuilder private var rows: some View {
        let starting = fleet.starting.filter { shows($0.draft) && Self.matches($0.prompt, query) }
        let awaited = fleet.awaited(in: drafts).filter { shows($0.draft) && Self.matches($0.prompt, query) }
        let cards = Self.cards(open: draft, typed: typed, unsent: drafts.unsent,
                               sent: Set(drafts.sent.compactMap { $0.request?.draftKey }), query: query, shows: shows)
        // Room for a row's fill, which reaches past the row and would be cut off at the edges.
        let padded = !listed && !(starting.isEmpty && awaited.isEmpty && cards.isEmpty)
        if padded { Color.clear.frame(height: Space.p8) }
        ForEach(starting) { start in
            row { StartingCard(start: start, fleet: fleet) }
        }
        ForEach(awaited) { request in
            row {
                AwaitedCard(request: request, fleet: fleet, open: request.draft.key == draft?.key) {
                    open(request.draft)
                }
            }
        }
        ForEach(cards) { card in
            row {
                DraftCard(draft: card.draft, fleet: fleet, text: card.text, attachments: card.attachments,
                          open: card.id == draft?.key) {
                    open(card.draft)
                } drop: {
                    drafts.drop(card.draft)
                    if draft?.key == card.id { draft = nil }
                }
            }
        }
        if padded { Color.clear.frame(height: Space.p8) }
    }

    private func open(_ next: Draft) {
        if draft?.key != next.key { draft = next }
    }

    @ViewBuilder private func row(@ViewBuilder _ content: () -> some View) -> some View {
        if listed {
            content().taskListRow()
        } else {
            content().frame(maxWidth: 760).padding(.horizontal, Theme.paneMargin)
        }
    }
}
