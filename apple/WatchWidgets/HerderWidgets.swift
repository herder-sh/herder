import SwiftUI
import WatchLink
import WidgetKit

/// How many sessions need you, in the Smart Stack and as a complication. It reads what the
/// watch app keeps in their App Group, and changes when the app reloads it, as that count or
/// those sessions change; tapping it opens the app.
@main
struct NeedsYouWidget: Widget {
    var body: some WidgetConfiguration {
        StaticConfiguration(kind: "needs-you", provider: NeedsYouTimeline()) { entry in
            NeedsYouFace(entry: entry)
                .containerBackground(.fill.tertiary, for: .widget)
        }
        .configurationDisplayName("Need you")
        .description("How many herder sessions wait for you.")
        .supportedFamilies([.accessoryRectangular, .accessoryCircular])
    }
}

struct NeedsYouEntry: TimelineEntry {
    let date: Date
    let snapshot: WatchSnapshot
    /// The Smart Stack brings the widget up while something waits for you.
    var relevance: TimelineEntryRelevance? {
        TimelineEntryRelevance(score: snapshot.needsYou > 0 ? 50 : 0)
    }
}

struct NeedsYouTimeline: TimelineProvider {
    /// The ages move on every ten minutes for two hours, then the timeline is asked again;
    /// the app reloads it sooner when the sessions change.
    static let step: TimeInterval = 10 * 60
    static let steps = 12

    func placeholder(in context: Context) -> NeedsYouEntry {
        NeedsYouEntry(date: .now, snapshot: WatchSnapshot(
            needsYou: 2, first: [.init(title: "p22-fleet-link", updatedAt: .now), .init(title: "fix-login-flake", updatedAt: .now)]))
    }

    func getSnapshot(in context: Context, completion: @escaping (NeedsYouEntry) -> Void) {
        completion(context.isPreview ? placeholder(in: context) : NeedsYouEntry(date: .now, snapshot: kept()))
    }

    func getTimeline(in context: Context, completion: @escaping (Timeline<NeedsYouEntry>) -> Void) {
        let snapshot = kept(), now = Date.now
        let entries = (0..<Self.steps).map { NeedsYouEntry(date: now.addingTimeInterval(Double($0) * Self.step), snapshot: snapshot) }
        completion(Timeline(entries: entries, policy: .after(now.addingTimeInterval(Double(Self.steps) * Self.step))))
    }

    private func kept() -> WatchSnapshot {
        WatchSnapshot.load(from: UserDefaults(suiteName: WatchSnapshot.appGroup)) ?? WatchSnapshot(needsYou: 0, first: [])
    }
}

struct NeedsYouFace: View {
    let entry: NeedsYouEntry
    @Environment(\.widgetFamily) private var family

    var body: some View {
        switch family {
        case .accessoryCircular: NeedsYouCircle(snapshot: entry.snapshot)
        default: NeedsYouRectangle(snapshot: entry.snapshot, date: entry.date)
        }
    }
}
