import Herder
import SwiftUI

/// A session in a list: state, title, what it's doing, and where it runs.
struct SessionRow: View {
    let session: SessionSummary
    var showsProject = true
    /// The project's icon image, when known.
    var projectIcon: ProjectIconImage?

    var body: some View {
        HStack(alignment: .top, spacing: Space.p8) {
            if session.depth > 0 {
                TreeLine().frame(width: CGFloat(session.depth) * 14)
            }
            StatusGlyph(state: session.state)
                .padding(.top, 1)
            VStack(alignment: .leading, spacing: Space.p2) {
                HStack(alignment: .firstTextBaseline, spacing: Space.p6) {
                    Text(session.title)
                        .font(Theme.title)
                        .foregroundStyle(Theme.text)
                        .lineLimit(1)
                    if session.children > 0 {
                        Label("\(session.children)", systemImage: "point.3.connected.trianglepath.dotted")
                            .labelStyle(.titleAndIcon)
                            .font(Theme.caption)
                            .foregroundStyle(Theme.secondary)
                            .help(session.children == 1 ? "1 child session" : "\(session.children) child sessions")
                    }
                    if session.childrenNeedYou > 0 {
                        HStack(spacing: Space.p4) {
                            Circle().fill(Theme.attention).frame(width: 6, height: 6)
                            Text("\(session.childrenNeedYou) need you").foregroundStyle(Theme.secondary)
                        }
                        .font(Theme.caption)
                    }
                    Spacer(minLength: 4)
                    CatchingUpMark(catchingUp: session.catchingUp)
                    Text(session.age)
                        .font(Theme.meta)
                        .foregroundStyle(Theme.tertiary)
                }
                Text(session.activity)
                    .font(Theme.body)
                    .foregroundStyle(Theme.secondary)
                    .lineLimit(1)
                HStack(spacing: Space.p6) {
                    if showsProject && !session.project.isEmpty {
                        ProjectIcon(projectId: session.projectId, name: session.project, image: projectIcon, size: 14)
                        Text(session.project).foregroundStyle(Theme.secondary)
                    }
                    if !session.branch.isEmpty && session.branch != session.title {
                        if showsProject && !session.project.isEmpty {
                            Text("·").foregroundStyle(Theme.tertiary)
                        }
                        Text(session.branch)
                            .font(Theme.monoSmall)
                            .foregroundStyle(Theme.tertiary)
                            .lineLimit(1)
                            .truncationMode(.middle)
                    }
                    Spacer(minLength: 4)
                    ThreadBadge(threads: session.threads)
                    ForEach(session.prs.sorted { $0.state.rank < $1.state.rank }.prefix(2), id: \.number) {
                        PRBadge(pr: $0)
                    }
                    if session.prs.count > 2 {
                        Text("+\(session.prs.count - 2)").foregroundStyle(Theme.tertiary)
                    }
                    Image(systemName: "server.rack").imageScale(.small).foregroundStyle(Theme.tertiary)
                    Text(session.machineOffline ? "\(session.machine) offline"
                         : session.fromHub ? "\(session.machine) not connected" : session.machine)
                        .foregroundStyle(Theme.tertiary)
                        .lineLimit(1)
                        .truncationMode(.tail)
                }
                .font(Theme.meta)
            }
        }
        .padding(.vertical, Space.p8)
        .contentShape(.rect)
    }
}

/// A session being written and not sent yet, laid out as a task row: a pencil where the state
/// glyph goes, its prompt as the title, "Draft", its project and how much is attached under it.
/// Filled while it is the draft open beside the list. A click opens it; the cross drops it, on the
/// Mac on hover or while open.
struct DraftCard: View {
    let draft: Draft
    let fleet: Fleet
    /// The prompt as typed so far.
    let text: String
    var attachments = 0
    /// Whether it is the draft open beside the list.
    let open: Bool
    let select: () -> Void
    let drop: () -> Void
    @Environment(\.touchLayout) private var touch
    @State private var hovering = false

    var body: some View {
        let prompt = text.trimmingCharacters(in: .whitespacesAndNewlines)
        PendingRow(symbol: "pencil", title: prompt.isEmpty ? "New session" : String(prompt.prefix { !$0.isNewline }),
                   line: ["Draft", project, attached].filter { !$0.isEmpty }.joined(separator: " · "), filled: open,
                   hovering: hovering) {
            IconButton(symbol: "xmark", help: "Drop draft", action: drop)
                .controlSize(.small)
                // Always on touch, which has no hover.
                .opacity(touch || hovering || open ? 1 : 0)
        }
        .contentShape(.rect)
        .onTapGesture(perform: select)
        .onHover { hovering = $0 }
        .accessibilityElement(children: .combine)
        .accessibilityLabel(prompt.isEmpty ? "New session draft" : "Draft: \(prompt)")
        .accessibilityAddTraits(.isButton)
        .accessibilityAction { select() }
        .accessibilityAction(named: "Drop draft") { drop() }
    }

    private var attached: String {
        attachments == 0 ? "" : attachments == 1 ? "1 attachment" : "\(attachments) attachments"
    }

    /// The draft's project, or the folder of its path.
    private var project: String {
        fleet.lists.projects.first { $0.id == draft.projectId }?.name
            ?? draft.repo.map { URL(fileURLWithPath: $0).lastPathComponent } ?? ""
    }
}

/// A session sent from a draft while its machine creates it, laid out as a draft's row with a
/// spinner, until the session itself takes its place in the list.
struct StartingCard: View {
    let start: StartingSession
    let fleet: Fleet

    var body: some View {
        let machine = fleet.machines.first { $0.hostId == start.draft.hostId }?.name ?? start.draft.hostId
        PendingRow(symbol: nil, title: start.prompt.isEmpty ? "New session" : String(start.prompt.prefix { !$0.isNewline }),
                   line: "Starting on \(machine)…", filled: false, hovering: false) { EmptyView() }
            .accessibilityElement(children: .combine)
            .accessibilityIdentifier("starting-session")
    }
}

/// A request of yours waiting for the best machine, laid out as a starting session's row, with
/// where it stands under its prompt. A click opens its draft, which can cancel it.
struct AwaitedCard: View {
    let request: AwaitedSession
    let fleet: Fleet
    /// Whether its draft is open beside the list.
    let open: Bool
    let select: () -> Void
    @State private var hovering = false

    var body: some View {
        let title = request.prompt.isEmpty ? "New session" : String(request.prompt.prefix { !$0.isNewline })
        PendingRow(symbol: nil, title: title, line: BestMachine.status(of: request.placement, in: fleet.machines).text,
                   filled: open, hovering: hovering) { EmptyView() }
            .contentShape(.rect)
            .onTapGesture(perform: select)
            .onHover { hovering = $0 }
            .accessibilityElement(children: .combine)
            .accessibilityAddTraits(.isButton)
            .accessibilityAction { select() }
            .accessibilityIdentifier("awaited-session")
    }
}

/// A draft's or a starting session's row, on a task row's grid: `symbol`, or a spinner for
/// `nil`, in the state glyph's column, the title, and its line under it in the meta colour.
private struct PendingRow<Trailing: View>: View {
    let symbol: String?
    let title: String
    let line: String
    let filled: Bool
    let hovering: Bool
    @ViewBuilder var trailing: Trailing

    var body: some View {
        HStack(alignment: .top, spacing: Space.p8) {
            Group {
                if let symbol {
                    Image(systemName: symbol).font(Theme.caption).foregroundStyle(Theme.tertiary)
                } else {
                    ProgressView().controlSize(.mini).tint(Theme.secondary)
                }
            }
            .frame(width: 16, height: 16)
            .padding(.top, 1)
            VStack(alignment: .leading, spacing: Space.p2) {
                Text(title).font(Theme.title).foregroundStyle(Theme.secondary).lineLimit(1)
                Text(line).font(Theme.body).foregroundStyle(Theme.tertiary).lineLimit(1)
            }
            Spacer(minLength: Space.p8)
            trailing
        }
        .padding(.vertical, Space.p8)
        .frame(maxWidth: .infinity, alignment: .leading)
        // The fill reaches past the content sideways, as a task row's highlight does, so the text
        // stays on the list's edge. Not up or down, where it would cover the rows next to it.
        .background {
            RoundedRectangle(cornerRadius: Radius.md)
                .fill(filled ? Theme.raised : hovering ? Theme.raised.opacity(0.6) : .clear)
                .padding(.horizontal, -Space.p8)
        }
    }
}

/// The elbow that ties a child session, or a provider agent, to its parent.
struct TreeLine: View {
    var body: some View {
        GeometryReader { geometry in
            Path { path in
                let x = geometry.size.width - 6
                path.move(to: CGPoint(x: x, y: -8))
                path.addLine(to: CGPoint(x: x, y: 11))
                path.addLine(to: CGPoint(x: geometry.size.width + 2, y: 11))
            }
            .stroke(Theme.tertiary, lineWidth: 1)
        }
    }
}

extension PrState {
    /// Open and draft PRs first, as the TUI lists them.
    var rank: Int {
        switch self {
        case .open, .draft: 0
        case .merged, .closed: 1
        }
    }
}

/// A session catching up with its machine (`SessionModel.catchingUp(to:)`), as after a
/// reconnect: a mini spinner, with "Catching up…" beside it where `labelled`. It comes once the
/// session has been behind for `delay`, so the moment between its machine listing a new event
/// and the event arriving shows nothing, and goes the moment the session is current.
struct CatchingUpMark: View {
    let catchingUp: Bool
    var labelled = false
    @State private var behindLong = false

    static let delay: Duration = .seconds(1)

    var body: some View {
        // Empty while it shows nothing, and still in the view, for its timer.
        HStack(spacing: 4) {
            if catchingUp && behindLong {
                // On a line of text, which rows line up by their first baseline: the spinner's
                // own baseline sat under the title, and its row grew while it showed.
                Text(verbatim: "0").font(Theme.meta).hidden()
                    .frame(width: 16)
                    .overlay { ProgressView().controlSize(.mini).tint(Theme.secondary) }
                    .accessibilityElement()
                    .accessibilityLabel("Catching up")
                    .accessibilityIdentifier("catchingUp")
                if labelled {
                    Text("Catching up…").foregroundStyle(Theme.secondary).lineLimit(1)
                        .accessibilityHidden(true)
                }
            }
        }
        .fixedSize()
        .task(id: catchingUp) {
            behindLong = false
            guard catchingUp else { return }
            try? await Task.sleep(for: Self.delay)
            if !Task.isCancelled { behindLong = true }
        }
    }
}
