import Foundation
@testable import HerderKit
import SwiftUI
import Testing

@MainActor struct DesignSystemTests {
    private struct Account: Identifiable, Equatable {
        let id: String
        let left: Int
    }

    private let columns: [SortableColumn<Account>] = [
        SortableColumn("Account", value: \.id) { _ in EmptyView() },
        SortableColumn("Left", value: \.left) { _ in EmptyView() },
        SortableColumn("Actions") { _ in EmptyView() },
    ]
    private let accounts = [
        Account(id: "work-10", left: 40), Account(id: "Personal", left: 90),
        Account(id: "work-9", left: 40), Account(id: "aws", left: 10),
    ]

    @Test func aTableSortsByTheClickedColumnEitherWay() {
        let ascending = SortableTable.sorted(accounts, columns, by: TableSort(column: "Left"))
        #expect(ascending.map(\.id) == ["aws", "work-10", "work-9", "Personal"])
        let descending = SortableTable.sorted(accounts, columns, by: TableSort(column: "Left", ascending: false))
        #expect(descending.map(\.id) == ["Personal", "work-10", "work-9", "aws"])
    }

    @Test func textSortsAsFinderDoes() {
        let sorted = SortableTable.sorted(accounts, columns, by: TableSort(column: "Account"))
        #expect(sorted.map(\.id) == ["aws", "Personal", "work-9", "work-10"])
    }

    @Test func aColumnThatDoesNotSortKeepsTheOrderGiven() {
        #expect(SortableTable.sorted(accounts, columns, by: TableSort(column: "Actions")) == accounts)
        #expect(SortableTable.sorted(accounts, columns, by: TableSort(column: "Gone")) == accounts)
    }

    /// Skills on an iPhone: a skill column, providers, three machines and a menu need more
    /// than the 370 pt between an iPhone's margins, so the table scrolls sideways there.
    @Test func aTableNeedsItsFixedColumnsAndRoomForTheOthers() {
        let skills: [SortableColumn<Account>] = [
            SortableColumn("Skill", value: \.id) { _ in EmptyView() },
            SortableColumn("Providers", width: 70) { _ in EmptyView() },
            SortableColumn("devbox", width: 84) { _ in EmptyView() },
            SortableColumn("studio", width: 84) { _ in EmptyView() },
            SortableColumn("laptop", width: 84) { _ in EmptyView() },
            SortableColumn("", width: 30) { _ in EmptyView() },
        ]
        #expect(SortableTable<Account>.minimumWidth(skills) == 140 + 70 + 84 * 3 + 30 + Theme.cellPadding * 5)
        #expect(SortableTable<Account>.minimumWidth(skills) > 370)
        #expect(SortableTable<Account>.minimumWidth([]) == 0)
    }

    @Test func clickingTheSortedColumnFlipsItAndAnotherSortsAscending() {
        let sort = TableSort(column: "Left")
        #expect(sort.toggled("Left") == TableSort(column: "Left", ascending: false))
        #expect(sort.toggled("Left").toggled("Left") == sort)
        #expect(TableSort(column: "Left", ascending: false).toggled("Account") == TableSort(column: "Account"))
    }

    @Test func aDeviceKeepsTheSortAsText() {
        for sort in [TableSort(column: "Session left", ascending: false), TableSort(column: "a|b")] {
            #expect(TableSort(stored: sort.stored) == sort)
        }
        #expect(TableSort(stored: "") == nil)
        #expect(TableSort(stored: "Left|sideways") == nil)
    }

    @Test func theSignalStripHidesZeros() {
        let signals = [
            Signal(id: "needs", count: 0, label: "need you", urgency: .needsYou),
            Signal(id: "running", count: 3, label: "running", urgency: .running),
            Signal(id: "failed", count: 1, label: "failed", urgency: .failing),
        ]
        #expect(SignalStrip.shown(signals).map(\.id) == ["running", "failed"])
        #expect(SignalStrip.shown([signals[0]]).isEmpty)
    }

    @Test func aSignalFiltersAndASecondTapClearsIt() {
        #expect(SignalStrip.toggled(nil, "running") == "running")
        #expect(SignalStrip.toggled("running", "running") == nil)
        #expect(SignalStrip.toggled("failed", "running") == "running")
    }

    @Test func timesAreRelativeWithTheExactOneAside() {
        let now = Date(timeIntervalSince1970: 1_791_127_679)
        #expect(RelativeTime.text(now.addingTimeInterval(-20), now: now) == "just now")
        // ICU puts a no-break space between the number and its unit.
        let minutes = RelativeTime.text(now.addingTimeInterval(-190), now: now).replacing("\u{A0}", with: " ")
        #expect(minutes.hasPrefix("3 min") && minutes.hasSuffix("ago"))
        let exact = RelativeTime.exact(now)
        #expect(exact.contains("2026") && !exact.contains("2026-10"))
    }
}

@MainActor struct DesignTokenTests {
    /// A removal that reaches more than one machine, or cannot be undone, asks for the name;
    /// one that reaches one machine and can be undone does not.
    @Test func aFleetWideOrIrreversibleRemovalAsksForTheName() {
        func removal(_ scope: Scope, recovery: String?) -> DestructiveAction {
            DestructiveAction(verb: "Remove", object: "Claude login", identity: "ops@example.com",
                              scope: scope, recovery: recovery) { nil }
        }
        #expect(removal(.hub("studio"), recovery: "Add it again.").needsTyping)
        #expect(removal(.allMachines, recovery: "Add it again.").needsTyping)
        #expect(removal(.machine("trash-can-01"), recovery: nil).needsTyping)
        #expect(!removal(.machine("trash-can-01"), recovery: "Add it again.").needsTyping)
        #expect(!removal(.device, recovery: "Pair again.").needsTyping)
    }

    /// The question names what is removed, not its name or scope, which the facts state once;
    /// the red button names the scope again.
    @Test func aRemovalAsksAboutTheObjectAndItsButtonNamesTheScope() {
        let hub = DestructiveAction(verb: "Remove", object: "Claude login", identity: "ops@example.com",
                                    scope: .hub("studio")) { nil }
        #expect(hub.title == "Remove this Claude login?")
        #expect(hub.confirmTitle == "Remove from hub studio")
        let device = DestructiveAction(verb: "Forget", object: "machine", identity: "trash-can-01",
                                       scope: .device, preposition: "on", recovery: "Pair again.") { nil }
        #expect(device.title == "Forget this machine?")
        #expect(device.confirmTitle == "Forget on this device")
    }

    /// The red callout says what is lost for good, in the screen's own words when it has them.
    @Test func anIrreversibleRemovalSaysWhatIsLost() {
        let plain = DestructiveAction(verb: "Remove", object: "machine", identity: "trash-can-01",
                                      scope: .hub("studio")) { nil }
        #expect(plain.irreversibleMessage == "herder can’t bring it back once it’s gone.")
        let login = DestructiveAction(verb: "Remove", object: "Claude login", identity: "ops@example.com",
                                      scope: .hub("studio"),
                                      irreversible: "The sign-in is deleted.") { nil }
        #expect(login.irreversibleMessage == "The sign-in is deleted.")
    }

    @Test func aScopeSaysWhatItReaches() {
        #expect(Scope.hub("studio").reach == "every machine on hub studio")
        #expect(Scope.hub("").reach == "every machine on the hub")
        #expect(Scope.machine("trash-can-01").reach == "only trash-can-01")
        #expect(Scope.hub("studio").tag == "Hub · all machines")
        #expect(Scope.machine("trash-can-01").tag == "trash-can-01")
        #expect(Scope.hub("studio").isFleetWide && Scope.allMachines.isFleetWide)
        #expect(!Scope.machine("a").isFleetWide && !Scope.device.isFleetWide)
    }

    /// Status that needs no answer is neutral: only needs-you, success and failure are coloured.
    @Test func quietStatusesAreNeutral() {
        #expect(Theme.merged == Theme.secondary)
        #expect(Theme.limit == Theme.secondary)
        #expect(Theme.child == Theme.secondary)
        #expect(Theme.link == Theme.accent)
    }

    /// An identifier in running text breaks only after "@", "." or "/", never at a hyphen
    /// and never right after "~/", and reads the same.
    @Test func anIdentifierBreaksOnlyBetweenItsParts() {
        let invisible: Set<Character> = ["\u{2060}", "\u{200B}"]
        let path = "~/code/app".unbroken + " on " + "trash-can-01".unbroken
        #expect(path.filter { !invisible.contains($0) } == "~/code/app on trash-can-01")
        #expect(path.hasPrefix("\u{2060}~\u{2060}\u{2060}/\u{2060}code"))
        #expect(path.contains("code\u{2060}/\u{200B}app"))
        #expect(path.contains("trash\u{2060}-\u{2060}can"))
        let email = "platform-release-oncall-team@example.com".unbroken
        #expect(email.contains("team\u{2060}@\u{200B}example\u{2060}.\u{2060}com"))
        #expect("build-01.tailnet.ts.net".unbroken.contains("01\u{2060}.\u{200B}tailnet"))
        #expect(!email.contains("-\u{200B}"))
    }

    /// A name too long to keep whole breaks after its separators, never before one.
    @Test func aNameTooLongForALineBreaksAfterItsHyphens() {
        let invisible: Set<Character> = ["\u{2060}", "\u{200B}"]
        let name = "build-runner-eu-west-1.example.com".breakable
        #expect(name.filter { !invisible.contains($0) } == "build-runner-eu-west-1.example.com")
        #expect(name.contains("build\u{2060}-\u{200B}runner"))
        #expect(name.contains("1\u{2060}.\u{200B}example"))
        #expect(!name.contains("\u{200B}-"))
        #expect("~/code/app".breakable.hasPrefix("\u{2060}~\u{2060}\u{2060}/\u{2060}code"))
    }

    /// What has to fit a line to stay whole is the text's longest word: the machine's name.
    @Test func aNameIsTheTextsLongestWord() {
        #expect(NameText.name(in: "Terminal on build-runner-eu-west-1") == "build-runner-eu-west-1")
        #expect(NameText.name(in: "studio") == "studio")
        #expect(NameText.name(in: "") == "")
    }

    /// A disclosure row can lead with a mark from any file.
    @Test func aDisclosureRowTakesALeadingMark() {
        let row = DisclosureRow(title: "Tailscale", value: "Working", isExpanded: .constant(false)) {
            Image(systemName: "network")
        } content: {
            Text("100.64.0.7")
        }
        #expect(row.title == "Tailscale" && row.value == "Working")
    }

    @Test func aBotsScopeNamesTheBotAndItsMachine() {
        let kim = DestructiveAction(verb: "Remove", object: "person", identity: "Kim",
                                    scope: .bot("trash-can", machine: "studio"), recovery: "Add them again.") { nil }
        #expect(kim.title == "Remove person Kim from bot trash-can?")
        #expect(kim.confirmTitle == "Remove from bot trash-can")
        #expect(!kim.needsTyping)
        #expect(Scope.bot("trash-can", machine: "studio").tag == "trash-can on studio")
        #expect(Scope.bot("trash-can", machine: "studio").reach == "only bot trash-can on studio")
    }

    @Test func controlsAreOnTheFourPointGrid() {
        for height in [ControlHeight.sm, ControlHeight.md, ControlHeight.lg] {
            #expect(height.truncatingRemainder(dividingBy: 2) == 0)
        }
        #expect(ControlHeight.of(.small) == ControlHeight.sm)
        #expect(ControlHeight.of(.regular) == ControlHeight.md)
        #expect(ControlHeight.of(.large) == ControlHeight.lg)
        #expect(HeaderControl.height == ControlHeight.md)
    }
}
