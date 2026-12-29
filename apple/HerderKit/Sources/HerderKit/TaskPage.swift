import Herder
import SwiftUI

/// A task's page: on the Mac it slides over the board from the right (Esc closes it, the arrow
/// keys move to the next card); on iPhone it is pushed. Its title, project, area (a picker the
/// person moves the task with; a bottom sheet on iPhone) and source; where it is (To do,
/// Working, Checking, Done); its spec, each criterion with its state and evidence, which a
/// separate agent checks; what it is linked to; its timeline; and the person's one action:
/// Answer a question, Send back from Checking, or Start a tracker item.
// screen: task-page
struct TaskPage: View {
    let fleet: Fleet
    var model = FleetTasks.shared
    /// The card's `BoardCard.id`.
    let id: String
    /// Closes the page over the board on the Mac; nil when pushed.
    var close: (() -> Void)?
    @State private var reply = ""
    @State private var sending = false
    @State private var refusal: String?
    @State private var picksArea = false
    @Environment(\.openURL) private var openURL
    @Environment(\.touchLayout) private var touch

    var body: some View {
        let lookup = TaskLookup(fleet: fleet, model: model)
        Group {
            if let card = lookup.card(id) {
                ScrollView {
                    VStack(alignment: .leading, spacing: Space.p20) {
                        header(card)
                        if let refusal { Callout(.danger, title: refusal) }
                        facts(card, lookup)
                        // The bars with their names under them: the circles' labels broke
                        // mid-word in the page's width.
                        FlowProgress(steps: CardWords.steps, current: CardWords.step(card.stage))
                            .environment(\.touchLayout, true)
                        if let entry = card.entry {
                            action(card, entry)
                            spec(entry, card)
                            linked(entry, lookup)
                            timeline(entry)
                        } else if let item = card.item {
                            itemSection(item, card)
                        }
                    }
                    .padding(touch ? Theme.margin : Space.p20)
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                .task(id: card.id) {
                    if let entry = card.entry, let answered = entry.entry.answeredAt.flatMap(Timestamp.date),
                       entry.entry.seenAt.flatMap(Timestamp.date).map({ $0 < answered }) ?? true {
                        await model.markSeen(entry, send: fleet.taskSend)
                    }
                }
                .sheet(isPresented: $picksArea) {
                    AreaPickerSheet(areas: lookup.areas(card.projectId).filter { !$0.archived },
                                    selected: card.areaId) { area in move(card, to: area) }
                }
            } else {
                EmptyState(symbol: TaskWords.symbol, title: "This task is gone",
                           message: "It may have been dropped, or its hub can’t be reached.")
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .background(.ground)
        .navigationTitle(lookup.card(id)?.title ?? "Task")
        #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
        #endif
    }

    private func header(_ card: BoardCard) -> some View {
        HStack(alignment: .top, spacing: Space.p12) {
            VStack(alignment: .leading, spacing: Space.p6) {
                Text(card.title).font(Theme.heading).foregroundStyle(Theme.text)
                    .fixedSize(horizontal: false, vertical: true)
                if let needs = card.needsYou {
                    let line = CardWords.needsYou(needs)
                    Label {
                        Text(line.text).foregroundStyle(Theme.secondary)
                    } icon: {
                        Image(systemName: line.symbol).foregroundStyle(line.red ? Theme.failure : Theme.secondary)
                    }
                    .font(Theme.meta)
                }
            }
            Spacer(minLength: 0)
            if let close {
                IconButton(symbol: "xmark", help: "Close", action: close)
                    .keyboardShortcut(.cancelAction)
            }
        }
    }

    private func facts(_ card: BoardCard, _ lookup: TaskLookup) -> some View {
        let areas = lookup.areas(card.projectId).filter { !$0.archived }
        let movable = card.entry.map { ![.done, .dropped].contains($0.entry.spec.status) } ?? false
        return KeyValueList(keyWidth: 80) {
            KeyValueRow("Project", lookup.projectName(card.projectId) ?? "No project")
            KeyValueRow(key: "Area") {
                if movable && !areas.isEmpty {
                    if touch {
                        Button { picksArea = true } label: {
                            HStack(spacing: Space.p4) {
                                Text(lookup.areaName(card.areaId) ?? "No area")
                                Image(systemName: "chevron.up.chevron.down").imageScale(.small)
                            }
                        }
                        .buttonStyle(.plain)
                        .font(Theme.body)
                        .foregroundStyle(Theme.text)
                        .accessibilityIdentifier("task-area")
                    } else {
                        Picker("Area", selection: Binding(get: { card.areaId }, set: { move(card, to: $0) })) {
                            if card.areaId == nil { Text("No area").tag(AreaId?.none) }
                            ForEach(areas, id: \.areaId) { area in Text(area.name).tag(Optional(area.areaId)) }
                        }
                        .labelsHidden()
                        .fixedSize()
                        .accessibilityIdentifier("task-area")
                    }
                } else {
                    KeyValueText(text: lookup.areaName(card.areaId) ?? "—")
                }
            }
            KeyValueRow(key: "Source") { source(card) }
        }
    }

    @ViewBuilder private func source(_ card: BoardCard) -> some View {
        switch card.source {
        case .item(let item):
            Link(destination: URL(string: item.task.task.url) ?? URL(fileURLWithPath: "/")) {
                Text("\(item.task.task.tracker.name) · \(item.task.trackerProjectName)")
            }
            .font(Theme.body)
        case .task(let entry):
            let from = entry.entry.spec.from.count
            KeyValueText(text: from == 0 ? "Your agent" : from == 1 ? "Your message to your agent"
                : "\(from) of your messages to your agent")
        }
    }

    /// Answer while the task waits on the person's answer; Send back while it is checking.
    @ViewBuilder private func action(_ card: BoardCard, _ entry: HubEntry) -> some View {
        if case .question? = card.needsYou {
            FormField(label: "Your answer") {
                TextInput(placeholder: "Answer", text: $reply, lines: 1...5)
            }
            HStack {
                Spacer()
                Button("Send") { send(entry, sendBack: false) }
                    .buttonStyle(.primary)
                    .disabled(sending || reply.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    .accessibilityIdentifier("task-answer")
            }
        } else if card.stage == .checking {
            FormField(label: "Send back", help: "Says why to the agent, and the task goes back to Working.") {
                TextInput(placeholder: "What still needs doing", text: $reply, lines: 1...5)
            }
            HStack {
                Spacer()
                Button("Send back") { send(entry, sendBack: true) }
                    .buttonStyle(.secondary)
                    .disabled(sending || reply.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    .accessibilityIdentifier("task-send-back")
            }
        }
    }

    private func spec(_ entry: HubEntry, _ card: BoardCard) -> some View {
        let criteria = entry.entry.spec.criteria
        return VStack(alignment: .leading, spacing: Space.p8) {
            SectionHeader(title: "Spec") {
                if let checks = card.checks {
                    Text(CardWords.passed(checks)).font(Theme.meta.monospacedDigit()).foregroundStyle(Theme.secondary)
                }
            }
            SettingsGroup {
                if criteria.isEmpty { EmptyRow(text: "No criteria yet") }
                ForEach(Array(criteria.enumerated()), id: \.offset) { index, criterion in
                    if index > 0 { RowDivider() }
                    let mark = CardWords.criterion(criterion.state)
                    HStack(alignment: .firstTextBaseline, spacing: Space.p8) {
                        Image(systemName: mark.symbol).foregroundStyle(mark.tone.foreground)
                            .accessibilityLabel(mark.word)
                        VStack(alignment: .leading, spacing: Space.p2) {
                            Text(criterion.text).font(Theme.body).foregroundStyle(Theme.text)
                                .fixedSize(horizontal: false, vertical: true)
                            Text(criterion.evidence ?? mark.word).font(Theme.meta).foregroundStyle(Theme.secondary)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                        Spacer(minLength: 0)
                    }
                    .padding(.horizontal, Theme.cellPadding)
                    .padding(.vertical, Space.p8)
                }
            }
            Text("A separate agent checks each criterion; the agent that did the work can’t pass its own.")
                .font(Theme.meta).foregroundStyle(Theme.tertiary)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    private func linked(_ entry: HubEntry, _ lookup: TaskLookup) -> some View {
        let spec = entry.entry.spec
        let evidence = spec.evidence.compactMap(CardWords.evidence)
        let failures = entry.entry.writeBacks.compactMap(CardWords.writeBackFailure)
        let rows = spec.sessions.count + spec.refs.count + spec.prs.count + evidence.count + failures.count
        return VStack(alignment: .leading, spacing: Space.p8) {
            SectionHeader("Linked", count: rows)
            SettingsGroup {
                if rows == 0 { EmptyRow(text: "Nothing linked yet") }
                ForEach(Array(failures.enumerated()), id: \.offset) { _, failure in
                    linkRow(failure, kind: "Tracker not updated", symbol: "exclamationmark.triangle", url: nil)
                    RowDivider()
                }
                ForEach(spec.sessions, id: \.sessionId) { session in
                    let summary = lookup.sessions[session.sessionId]
                    linkRow(summary?.title ?? "Session", kind: summary.map { "Session · \($0.state.label)" } ?? "Session",
                            symbol: "terminal", url: ShortcutActions.link(SessionKey(hostId: session.hostId, sessionId: session.sessionId)))
                    RowDivider()
                }
                ForEach(spec.prs, id: \.self) { pr in
                    linkRow(pr, kind: "Pull request", symbol: "arrow.triangle.pull", url: pr)
                    RowDivider()
                }
                ForEach(Array(spec.refs.enumerated()), id: \.offset) { _, ref in
                    reference(ref, lookup)
                    RowDivider()
                }
                ForEach(Array(evidence.enumerated()), id: \.offset) { _, item in
                    linkRow(item.text, kind: item.kind, symbol: "checkmark.seal", url: item.url)
                    RowDivider()
                }
            }
        }
    }

    private func reference(_ ref: LedgerRef, _ lookup: TaskLookup) -> some View {
        let role = ref.role == .completes ? "Completes" : "Related"
        switch ref.target {
        case .task(let item):
            return linkRow(ref.title ?? "\(item.tracker.name) \(item.taskId)", kind: "\(role) · \(item.tracker.name)",
                           symbol: "link", url: item.url)
        case .url(let url):
            return linkRow(ref.title ?? url, kind: "\(role) · Link", symbol: "link", url: url)
        }
    }

    private func linkRow(_ title: String, kind: String, symbol: String, url: String?) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: Space.p8) {
            Image(systemName: symbol).foregroundStyle(Theme.tertiary).frame(width: 16)
            VStack(alignment: .leading, spacing: Space.p2) {
                Text(title).font(Theme.body).foregroundStyle(url == nil ? Theme.text : Theme.link).lineLimit(2)
                Text(kind).font(Theme.meta).foregroundStyle(Theme.secondary)
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, Theme.cellPadding)
        .padding(.vertical, Space.p8)
        .contentShape(.rect)
        .onTapGesture { if let url = url.flatMap(URL.init(string:)) { openURL(url) } }
    }

    @ViewBuilder private func timeline(_ entry: HubEntry) -> some View {
        let task = entry.entry
        let completed: [(String, String)] = task.writeBacks.compactMap { writeBack in
            guard case .made(let at) = writeBack.state else { return nil }
            return ("Completed in \(writeBack.task.tracker.name)", day(at))
        }
        let events: [(String, String)] = [("Made", day(task.createdAt))]
            + (task.answeredAt.map { [("Answered", day($0))] } ?? [])
            + completed
            + [("Last changed", day(task.updatedAt))]
        VStack(alignment: .leading, spacing: Space.p8) {
            SectionHeader("Timeline")
            SettingsGroup {
                ForEach(Array(events.enumerated()), id: \.offset) { index, event in
                    if index > 0 { RowDivider() }
                    KeyValueRow(event.0, event.1)
                        .padding(.horizontal, Theme.cellPadding)
                        .padding(.vertical, Space.p8)
                }
            }
        }
    }

    private func day(_ timestamp: String) -> String {
        Timestamp.date(timestamp)?.formatted(date: .abbreviated, time: .shortened) ?? timestamp
    }

    /// A tracker item's page: its state, its run's links and Start.
    private func itemSection(_ item: HubTask, _ card: BoardCard) -> some View {
        let state = TaskWords.state(item.task.state)
        return VStack(alignment: .leading, spacing: Space.p12) {
            Badge(state.text, tone: state.tone, dot: true)
            if let message = item.task.message { Text(message).font(Theme.body).foregroundStyle(Theme.secondary) }
            HStack(spacing: Space.p8) {
                if let host = item.task.hostId, let session = item.task.sessionId,
                   let url = URL(string: ShortcutActions.link(SessionKey(hostId: host, sessionId: session))) {
                    Button("Open session") { openURL(url) }.buttonStyle(.secondary)
                }
                if let pr = item.task.prUrl, let url = URL(string: pr) {
                    Button("Pull request") { openURL(url) }.buttonStyle(.secondary)
                }
                if card.isNew {
                    StartTaskButton(task: item, projects: JobSheet.projects(fleet),
                                    going: model.starting.contains(item.id)) { projectId in
                        Task {
                            do {
                                try await fleet.startTask(item, projectId: projectId, model: model)
                            } catch {
                                refusal = TaskWords.startError(title: item.task.title, why: describe(error))
                            }
                            await fleet.refreshTasks(model)
                        }
                    }
                }
            }
        }
    }

    private func send(_ entry: HubEntry, sendBack: Bool) {
        sending = true
        Task {
            defer { sending = false }
            do {
                try await model.reply(entry, text: reply, sendBack: sendBack, send: fleet.taskSend)
                reply = ""
                refusal = nil
            } catch {
                refusal = TaskWords.failed(sendBack ? "send it back" : "send your answer", why: describe(error))
            }
        }
    }

    private func move(_ card: BoardCard, to area: AreaId?) {
        guard let entry = card.entry, area != card.areaId else { return }
        Task {
            do {
                try await model.move(entry, to: area, send: fleet.taskSend)
                refusal = nil
            } catch {
                refusal = TaskWords.failed("move it", why: describe(error))
            }
        }
    }
}

/// The area picker on iPhone: a bottom sheet of the project's areas, the task's checked.
// screen: task-area-picker
struct AreaPickerSheet: View {
    let areas: [ProjectArea]
    let selected: AreaId?
    let pick: (AreaId?) -> Void
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(alignment: .leading, spacing: Space.p12) {
            Text("Area").font(Theme.heading).foregroundStyle(Theme.text)
            SettingsGroup {
                ForEach(Array(areas.enumerated()), id: \.element.areaId) { index, area in
                    if index > 0 { RowDivider() }
                    Button {
                        pick(area.areaId)
                        dismiss()
                    } label: {
                        HStack {
                            Text(area.name).font(Theme.label).foregroundStyle(Theme.text)
                            Spacer()
                            if area.areaId == selected {
                                Image(systemName: "checkmark").foregroundStyle(Theme.accent)
                            }
                        }
                        .padding(.horizontal, Theme.cellPadding)
                        .frame(minHeight: Theme.rowHeight)
                        .contentShape(.rect)
                    }
                    .buttonStyle(.plain)
                }
            }
            Spacer(minLength: 0)
        }
        .padding(Theme.margin)
        .layer(.sheet)
        #if os(iOS)
        .presentationDetents([.medium])
        .presentationDragIndicator(.visible)
        #endif
        .forcedColorScheme()
    }
}
