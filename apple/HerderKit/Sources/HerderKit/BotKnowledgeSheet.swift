import Herder
import SwiftUI

/// A bot's instructions and memory, as one sheet: the instructions its owners write, then the
/// facts it keeps, each edited in place or deleted, with where it was learned. Members see both
/// and change neither.
// screen: bot-knowledge
struct BotKnowledgeSheet: View {
    let knowledge: BotKnowledge
    let name: String
    /// The bot's machine's name.
    let machine: String
    @State private var removal: DestructiveAction?
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        SheetScaffold(title: "Instructions & memory", subtitle: "\(name) on \(machine)", height: 680,
                      hint: knowledge.editable ? "People can also tell the bot to remember or forget things in chat." : "Only the machine’s owners change these.") {
            BotKnowledgeForm(knowledge: knowledge, name: name, machine: machine)
        } footer: {
            Spacer()
            if knowledge.editable {
                Button("Clear Memory…", role: .destructive) { removal = clearing }
                    .buttonStyle(.danger)
                    .disabled(knowledge.list.isEmpty)
                    .accessibilityIdentifier("bot-clear-memory")
            }
            Button("Done") { dismiss() }
                .buttonStyle(.primary)
                .keyboardShortcut(.defaultAction)
        }
        .task { await knowledge.reload() }
        .destructiveConfirmation($removal)
    }

    /// Deleting every fact the bot keeps, stated in full.
    private var clearing: DestructiveAction {
        let count = knowledge.list.count
        return DestructiveAction(
            verb: "Delete", object: "the memory of bot", identity: name, scope: .machine(machine),
            consequences: [count == 1 ? "The 1 fact it remembers is deleted." : "All \(count) facts it remembers are deleted.",
                           "Its instructions stay; new conversations start knowing only those."],
            recovery: nil) {
            await knowledge.clear()
            return knowledge.error
        }
    }
}

/// The sheet's sections, on a `BotKnowledge` alone so they can be drawn without a fleet.
struct BotKnowledgeForm: View {
    @Bindable var knowledge: BotKnowledge
    /// The bot's name, and its machine's.
    let name: String
    let machine: String
    /// The fact being edited, with its text so far.
    @State private var editing: (id: FactId, text: String)?
    @State private var adding = ""
    @State private var removal: DestructiveAction?

    var body: some View {
        VStack(alignment: .leading, spacing: Space.p8) {
            SectionHeader("Instructions")
            if knowledge.editable {
                TextInput(placeholder: "What every conversation should know: tone, conventions, who to ask…",
                          text: $knowledge.instructions, lines: 5...14)
                    .environment(\.fieldInvalid, knowledge.instructionsProblem != nil)
                    .accessibilityIdentifier("bot-instructions")
                Text(knowledge.instructionsProblem ?? "Markdown. Every new session the bot starts is told these first.")
                    .font(Theme.meta)
                    .foregroundStyle(knowledge.instructionsProblem == nil ? Theme.tertiary : Theme.danger)
                    .fixedSize(horizontal: false, vertical: true)
                if knowledge.changed {
                    HStack(spacing: Space.p8) {
                        Spacer()
                        Button("Revert") { knowledge.instructions = knowledge.saved }.buttonStyle(.secondary)
                        Button("Save") { Task { await knowledge.saveInstructions() } }
                            .buttonStyle(.primary)
                            .disabled(knowledge.instructionsProblem != nil)
                            .accessibilityIdentifier("bot-instructions-save")
                    }
                    .controlSize(.small)
                }
            } else {
                TranscriptText(knowledge.saved.isEmpty ? "No instructions." : knowledge.saved, style: .subheadline,
                               color: knowledge.saved.isEmpty ? Theme.tertiary : Theme.text)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(Theme.cellPadding)
                    .surface(radius: Radius.md)
            }
        }
        memory
        if let error = knowledge.error {
            Callout(.danger, title: "Couldn’t change what \(name) knows", message: error)
                .accessibilityIdentifier("bot-memory-error")
        }
    }

    private var memory: some View {
        VStack(alignment: .leading, spacing: Space.p8) {
            SectionHeader("Memory", count: knowledge.list.isEmpty ? nil : knowledge.list.count)
            switch knowledge.facts {
            case .asking:
                ProgressView().controlSize(.small).frame(maxWidth: .infinity, minHeight: Theme.tallRowHeight)
            case .failed(let why):
                Callout(.danger, title: "Couldn’t load what \(name) remembers", message: why)
            case .loaded(let facts):
                SettingsGroup {
                    if facts.isEmpty {
                        EmptyRow(text: "Nothing yet. The bot saves what future conversations need as it learns it.")
                    }
                    ForEach(Array(facts.enumerated()), id: \.element.id) { index, fact in
                        if index > 0 { RowDivider() }
                        factRow(fact)
                    }
                    if knowledge.editable {
                        RowDivider()
                        HStack(spacing: Space.p8) {
                            TextInput(placeholder: "Add a fact, such as who leads a team", text: $adding)
                                .accessibilityIdentifier("bot-fact-new")
                            Button("Add") {
                                Task { if await knowledge.setFact(nil, adding) { adding = "" } }
                            }
                            .buttonStyle(.secondary)
                            .disabled(adding.trimmingCharacters(in: .whitespaces).isEmpty)
                        }
                        .padding(Space.p8)
                    }
                }
            }
        }
        .destructiveConfirmation($removal)
    }

    @ViewBuilder private func factRow(_ fact: BotFact) -> some View {
        if let editing, editing.id == fact.id {
            HStack(spacing: Space.p8) {
                TextInput(placeholder: fact.text, text: Binding(get: { editing.text }, set: { self.editing?.text = $0 }))
                    .accessibilityIdentifier("bot-fact-edit")
                Button("Cancel") { self.editing = nil }.buttonStyle(.secondary)
                Button("Save") {
                    Task { if await knowledge.setFact(fact.id, editing.text) { self.editing = nil } }
                }
                .buttonStyle(.primary)
            }
            .padding(Space.p8)
        } else {
            HStack(alignment: .top, spacing: Space.p12) {
                VStack(alignment: .leading, spacing: Space.p2) {
                    TranscriptText(fact.text, style: .subheadline)
                    HStack(spacing: Space.p6) {
                        Text(BotKnowledge.learned(fact)).font(Theme.meta).foregroundStyle(Theme.tertiary)
                        if let url = fact.thread?.url.flatMap(URL.init) {
                            Link("Open thread", destination: url).font(Theme.meta).foregroundStyle(Theme.accent)
                        }
                    }
                }
                Spacer(minLength: Space.p8)
                if knowledge.editable {
                    MoreMenu(help: "Actions for this fact") {
                        Button("Edit", systemImage: "pencil") { editing = (fact.id, fact.text) }
                        Divider()
                        Button("Delete…", systemImage: "trash", role: .destructive) { removal = deleting(fact) }
                    }
                    .controlSize(.small)
                }
            }
            .padding(.horizontal, Theme.cellPadding)
            .padding(.vertical, Space.p8)
            .frame(minHeight: Theme.tallRowHeight)
            .accessibilityIdentifier("bot-fact-\(fact.id)")
        }
    }

    /// Deleting `fact` from the bot's memory, stated in full.
    private func deleting(_ fact: BotFact) -> DestructiveAction {
        let text = fact.text.count > 60 ? fact.text.prefix(60).trimmingCharacters(in: .whitespaces) + "…" : fact.text
        return DestructiveAction(
            verb: "Delete", object: "fact", identity: "“\(text)”", scope: .bot(name, machine: machine),
            consequences: ["New conversations with \(name) no longer know it."],
            recovery: "Add it again under Memory, or tell the bot in chat.") {
            await knowledge.delete(fact.id)
            return knowledge.error
        }
    }
}

/// The bot page's Instructions & memory group: a row for each, both opening the sheet, each
/// saying what it holds.
struct BotKnowledgeRows: View {
    let knowledge: BotKnowledge
    let open: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: Space.p8) {
            SectionHeader("Instructions & memory")
            SettingsGroup {
                SummaryRow(title: "Instructions", value: knowledge.instructionsSummary, open: open)
                    .accessibilityIdentifier("bot-knowledge")
                RowDivider()
                SummaryRow(title: "Memory", value: knowledge.memorySummary, open: open)
            }
        }
    }
}
