import Herder
import SwiftUI

/// Says when a session's agents act for someone its machine does not have, so the machine
/// refuses their herder commands: someone since removed. A prompt of the reader's makes them
/// act for the reader.
// screen: acts-for
struct ActsForBanner: View {
    let machine: Machine
    /// The user the session's agents act for, its primary's for a child.
    let actsFor: UserId
    @State private var people: People

    init(fleet: Fleet, machine: Machine, actsFor: UserId) {
        self.init(people: People(fleet: fleet, hostId: machine.hostId), machine: machine, actsFor: actsFor)
    }

    /// With `people` of `machine` as given; tests pass ones with a fake machine.
    init(people: People, machine: Machine, actsFor: UserId) {
        self.machine = machine
        self.actsFor = actsFor
        _people = State(initialValue: people)
    }

    var body: some View {
        Group {
            if case .loaded(let people) = people.people, !people.contains(where: { $0.personId == actsFor }) {
                SessionColumnLayout {
                    HStack(alignment: .firstTextBaseline, spacing: Space.p8) {
                        Image(systemName: "person.crop.circle.badge.exclamationmark").foregroundStyle(Theme.attention)
                        Text(Self.message(machine.name))
                            .foregroundStyle(Theme.text)
                            .fixedSize(horizontal: false, vertical: true)
                        Spacer(minLength: 0)
                    }
                    .padding(.vertical, Space.p8)
                }
                .font(Theme.meta)
                .background(Theme.attentionSubtle)
                .overlay(alignment: .bottom) { Rectangle().fill(Theme.attentionBorder).frame(height: 1) }
                .accessibilityElement(children: .combine)
            }
        }
        .task(id: "\(machine.connection == .connected) \(actsFor)") {
            if machine.connection == .connected { await people.reload() }
        }
    }

    /// What the banner says; the person is gone from the machine, so it names no one.
    nonisolated static func message(_ machine: String) -> String {
        "These agents act for someone who is no longer on \(machine). Send a prompt and they act for you."
    }
}
