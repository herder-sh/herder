import SwiftUI
import WatchLink
import WidgetKit

/// The watch's colours: watchOS's own, as its system apps use them: orange only for what waits
/// for you, blue for what works, the rest the system's text levels on black. Here, as both the
/// watch app and the widget extension build this file, whose faces the watch app's demo
/// (`-screen widget`) shows for the screenshots.
enum Palette {
    static let needsYou = Color.orange
    static let running = Color.blue
    /// Text that says a session works.
    static let runningText = Color.blue
    static let text = Color.primary
    static let secondary = Color.secondary
    static let tertiary = Color.gray
    /// A row's line under its title.
    static let line = Color.secondary
    /// What you sent: the system's fill for a control on black.
    static let bubble = Color.gray.opacity(0.25)
}

/// The Smart Stack's rectangle: "2 need you", then the first two sessions with their ages.
struct NeedsYouRectangle: View {
    let snapshot: WatchSnapshot
    let date: Date

    var body: some View {
        VStack(alignment: .leading, spacing: 1) {
            HStack(spacing: 4) {
                Image("Mark")
                    .resizable()
                    .frame(width: 13, height: 13)
                    .clipShape(.circle)
                Text("herder")
            }
            .font(.caption2.weight(.semibold))
            .foregroundStyle(Palette.tertiary)
            if snapshot.needsYou == 0 {
                Text("Nothing needs you")
                    .font(.headline)
                    .foregroundStyle(Palette.text)
            } else {
                HStack(alignment: .firstTextBaseline, spacing: 5) {
                    Text("\(snapshot.needsYou)")
                        .font(.system(.title3, design: .rounded).weight(.bold))
                        .foregroundStyle(Palette.needsYou)
                        .widgetAccentable()
                    Text(snapshot.needsYou == 1 ? "needs you" : "need you")
                        .font(.headline)
                        .foregroundStyle(Palette.text)
                }
                ForEach(Array(snapshot.first.enumerated()), id: \.offset) { _, waiting in
                    let title = Text(waiting.title).foregroundStyle(Palette.secondary)
                    let age = Text("· \(WatchAge.text(since: waiting.updatedAt, now: date))")
                        .foregroundStyle(Palette.tertiary)
                    Text("\(title) \(age)")
                        .font(.footnote)
                        .lineLimit(1)
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// The complication's circle: the count, amber while something waits for you.
struct NeedsYouCircle: View {
    let snapshot: WatchSnapshot

    var body: some View {
        ZStack {
            AccessoryWidgetBackground()
            VStack(spacing: -2) {
                Text("\(snapshot.needsYou)")
                    .font(.system(.title2, design: .rounded).weight(.bold))
                    .foregroundStyle(snapshot.needsYou > 0 ? Palette.needsYou : Palette.text)
                    .widgetAccentable()
                Text("herder")
                    .font(.system(size: 9, weight: .semibold))
                    .foregroundStyle(Palette.tertiary)
            }
        }
        .accessibilityLabel(snapshot.needsYou == 1 ? "1 session needs you" : "\(snapshot.needsYou) sessions need you")
    }
}
