import SwiftUI
import WatchLink
import WidgetKit

/// The widget's faces, in the extension and in the watch app's demo (`-screen widget`), which
/// the screenshots show them through.
enum NeedsYouPalette {
    static let needsYou = Color(red: 0xE6 / 255, green: 0x9F / 255, blue: 0x00 / 255)
    static let tertiary = Color(red: 0x93 / 255, green: 0x93 / 255, blue: 0x93 / 255)
    static let text = Color(red: 0xF7 / 255, green: 0xF7 / 255, blue: 0xF7 / 255)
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
            .font(.system(size: 11.5, weight: .semibold))
            .foregroundStyle(NeedsYouPalette.tertiary)
            if snapshot.needsYou == 0 {
                Text("Nothing needs you")
                    .font(.headline)
                    .foregroundStyle(NeedsYouPalette.text)
            } else {
                HStack(alignment: .firstTextBaseline, spacing: 5) {
                    Text("\(snapshot.needsYou)")
                        .font(.system(.title3, design: .rounded).weight(.bold))
                        .foregroundStyle(NeedsYouPalette.needsYou)
                        .widgetAccentable()
                    Text(snapshot.needsYou == 1 ? "needs you" : "need you")
                        .font(.headline)
                        .foregroundStyle(NeedsYouPalette.text)
                }
                ForEach(Array(snapshot.first.enumerated()), id: \.offset) { _, waiting in
                    let title = Text(waiting.title).foregroundStyle(NeedsYouPalette.text.opacity(0.78))
                    let age = Text("· \(WatchAge.text(since: waiting.updatedAt, now: date))")
                        .foregroundStyle(NeedsYouPalette.tertiary)
                    Text("\(title) \(age)")
                        .font(.system(size: 13.5))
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
                    .foregroundStyle(snapshot.needsYou > 0 ? NeedsYouPalette.needsYou : NeedsYouPalette.text)
                    .widgetAccentable()
                Text("herder")
                    .font(.system(size: 9, weight: .semibold))
                    .foregroundStyle(NeedsYouPalette.tertiary)
            }
        }
        .accessibilityLabel(snapshot.needsYou == 1 ? "1 session needs you" : "\(snapshot.needsYou) sessions need you")
    }
}
