import Foundation
import Herder
@testable import HerderKit
import Testing

/// A host's workload sample, gibibytes given as such.
func workloadStats(cores: UInt32 = 8, cpu: Double = 34, load: (Double, Double, Double) = (1.2, 0.9, 0.7),
                   memory: (used: Double, total: Double) = (12.1, 32), swap: (used: Double, total: Double) = (0, 0),
                   disk: (free: Double, total: Double) = (120, 500), uptime: UInt64 = 3 * 86_400 + 7200,
                   warnings: [HostWarning] = [], sampledAt: Date = .now) -> HostStats {
    func bytes(_ gib: Double) -> UInt64 { UInt64(gib * Double(1 << 30)) }
    return HostStats(sampledAt: sampledAt.ISO8601Format(), cpuCores: cores, cpuPercent: cpu,
                     load1m: load.0, load5m: load.1, load15m: load.2,
                     memoryTotalBytes: bytes(memory.total), memoryUsedBytes: bytes(memory.used),
                     swapTotalBytes: bytes(swap.total), swapUsedBytes: bytes(swap.used),
                     diskTotalBytes: bytes(disk.total), diskFreeBytes: bytes(disk.free),
                     uptimeSecs: uptime, warnings: warnings)
}

struct WorkloadTextTests {
    @Test func eachWarningSaysWhyInAFewWords() {
        #expect(MachineWorkload.warnings([]) == nil)
        #expect(MachineWorkload.warnings([.load]) == "High load")
        #expect(MachineWorkload.warnings([.load, .swap, .disk, .unknown])
            == "High load · Low memory · Disk almost full · Overloaded")
        // Two warnings a newer host has, which this app reads as unknown, say it once.
        #expect(MachineWorkload.warnings([.unknown, .disk, .unknown]) == "Overloaded · Disk almost full")
        // A row says the one reason, or that there are several.
        #expect(MachineWorkload.reason([]) == nil)
        #expect(MachineWorkload.reason([.disk, .disk]) == "Disk almost full")
        #expect(MachineWorkload.reason([.load, .swap]) == "High load")
        #expect(MachineWorkload.reason([.unknown]) == "Overloaded")
        #expect(MachineWorkload.memoryShare(workloadStats()) == "38% · 12.1 / 32 GB")
    }

    @Test func figuresAreWrittenPlainly() {
        let busy = workloadStats(cores: 24, cpu: 97.6, load: (50.3, 48.1, 41.7), memory: (61.26, 64),
                                 swap: (14.2, 16), disk: (9, 1843))
        #expect(MachineWorkload.percent(busy.cpuPercent) == "98%")
        #expect(MachineWorkload.load(busy) == "50 · 48 · 42")
        #expect(MachineWorkload.cores(busy.cpuCores) == "24 cores")
        #expect(MachineWorkload.memory(busy) == "61.3 / 64 GB")
        #expect(MachineWorkload.swap(busy) == "14.2 GB of 16 GB")
        #expect(MachineWorkload.disk(busy) == "9 GB free of 1.8 TB")
        let calm = workloadStats()
        #expect(MachineWorkload.load(calm) == "1.2 · 0.9 · 0.7")
        #expect(MachineWorkload.swap(calm) == "None")
        #expect(MachineWorkload.disk(calm) == "120 GB free of 500 GB")
        // macOS sizes swap as it goes and says no total.
        #expect(MachineWorkload.swap(workloadStats(swap: (0.5, 0))) == "512 MB")
        #expect(MachineWorkload.uptime(3 * 86_400 + 7200) == "3 days")
        #expect(MachineWorkload.uptime(3600) == "1 hour")
        #expect(MachineWorkload.uptime(300) == "5 minutes")
        #expect(MachineWorkload.uptime(59) == "Under a minute")
        #expect(MachineWorkload.memoryPercent(calm).rounded() == 38)
        #expect(MachineWorkload.percent(140) == "100%")
    }
}

@MainActor struct MachineWorkloadTests {
    private func hub(_ hosts: [FleetHost], connection: ConnectionState = .connected) -> Machine {
        machine("h-hub", name: "herder-hub-0", sessions: [], hosts: hosts, connection: connection)
    }

    @Test func theHubsListedSampleIsTheMachines() throws {
        let stats = workloadStats(warnings: [.load])
        let machines = [machine("box", name: "box", sessions: []),
                        hub([FleetHost(hostId: "box", hostName: "box", online: true, lastSeen: Date.now.ISO8601Format(),
                                       stats: stats)])]
        let workload = try #require(MachineWorkload.of("box", among: machines))
        #expect(workload.online && workload.stats == stats && workload.current == stats)
        // No hub lists it: nothing to say.
        #expect(MachineWorkload.of("box", among: [machines[0]]) == nil)
    }

    @Test func anOfflineMachineKeepsItsLastKnownFiguresOffTheRow() throws {
        let seen = Date.now.addingTimeInterval(-2 * 3600)
        let stats = workloadStats(sampledAt: seen)
        let machines = [hub([FleetHost(hostId: "air", hostName: "air", online: false, lastSeen: seen.ISO8601Format(),
                                       stats: stats)])]
        let workload = try #require(MachineWorkload.of("air", among: machines))
        #expect(!workload.online && workload.stats == stats)
        #expect(workload.current == nil)
        #expect(abs((workload.lastSeen ?? .distantPast).timeIntervalSince(seen)) < 1)
        #expect(abs((workload.sampledAt ?? .distantPast).timeIntervalSince(seen)) < 1)
    }

    /// One hub's listing is taken whole: the hub that hears from the machine now wins over one
    /// with a newer sample that no longer does.
    @Test func theListingOfAHubThatHearsFromItWins() throws {
        let old = workloadStats(cpu: 10, sampledAt: .now.addingTimeInterval(-600))
        let new = workloadStats(cpu: 80)
        let machines = [
            hub([FleetHost(hostId: "box", hostName: "box", online: false, lastSeen: "", stats: new)]),
            machine("h-hub2", name: "other-hub", sessions: [],
                    hosts: [FleetHost(hostId: "box", hostName: "box", online: true, lastSeen: "", stats: old)]),
        ]
        let workload = try #require(MachineWorkload.of("box", among: machines))
        #expect(workload.stats == old && workload.online)
    }

    /// A hub that hears from the machine but has no stats (it predates them) wins over one with
    /// stale stats from when it last heard: no figures, rather than stale ones shown as live.
    @Test func anOnlineListingWithoutStatsHidesAnotherHubsStaleOnes() throws {
        let hour = Date.now.addingTimeInterval(-3600)
        let stale = workloadStats(sampledAt: hour)
        let machines = [
            hub([FleetHost(hostId: "box", hostName: "box", online: false, lastSeen: hour.ISO8601Format(), stats: stale)]),
            machine("h-hub2", name: "old-hub", sessions: [],
                    hosts: [FleetHost(hostId: "box", hostName: "box", online: true, lastSeen: Date.now.ISO8601Format())]),
        ]
        let workload = try #require(MachineWorkload.of("box", among: machines))
        #expect(workload.online && workload.stats == nil && workload.current == nil)
    }

    /// Of two listings that both hear from it, the newer sample wins.
    @Test func ofTwoOnlineListingsTheNewerSampleWins() throws {
        let old = workloadStats(cpu: 10, sampledAt: .now.addingTimeInterval(-600))
        let new = workloadStats(cpu: 80)
        let machines = [
            hub([FleetHost(hostId: "box", hostName: "box", online: true, lastSeen: "", stats: old)]),
            machine("h-hub2", name: "other-hub", sessions: [],
                    hosts: [FleetHost(hostId: "box", hostName: "box", online: true, lastSeen: "", stats: new)]),
        ]
        #expect(MachineWorkload.of("box", among: machines)?.stats == new)
    }

    @Test func aRowCarriesItsWorkloadAndAgents() throws {
        var machines = sampleFleetMachines()
        let stats = workloadStats(warnings: [.disk])
        let hubIndex = try #require(machines.firstIndex { $0.hostId == "h-hub" })
        machines[hubIndex].hosts[1].stats = stats
        let lists = Lists(machines: machines, sessions: [:])
        let rows = MachineRow.rows(machines, summaries: lists.machines, localNames: [])
        let can = try #require(rows.first { $0.hostId == "h-can" })
        let mbp = try #require(rows.first { $0.hostId == "h-mbp" })
        #expect(can.workload?.current == stats)
        // work-mbp's hub has no stats from it, and it is offline there.
        #expect(mbp.workload?.stats == nil && mbp.workload?.online == false)
        #expect(can.agents == (lists.working["h-can"]?.count ?? 0))
        #expect(mbp.agents == 3)
    }
}

struct WorkloadHistoryTests {
    private let start = Date(timeIntervalSince1970: 1_800_000_000)

    private func sample(_ seconds: TimeInterval, cpu: Double = 30) -> HostStats {
        workloadStats(cpu: cpu, sampledAt: start.addingTimeInterval(seconds))
    }

    @Test func aSampleIsKeptOnceAndOnlyWhenNewer() {
        var history = WorkloadHistory()
        let first = history.append(sample(0, cpu: 10))
        #expect(first)
        #expect(!history.drawable)
        // The hub resends the hosts with the same sample: it is kept once.
        let again = history.append(sample(0, cpu: 10))
        #expect(!again)
        let next = history.append(sample(15, cpu: 20))
        #expect(next)
        // A listing from another hub with an older sample adds nothing.
        let older = history.append(sample(5, cpu: 99))
        #expect(!older)
        #expect(history.samples.map(\.cpu) == [10, 20])
        #expect(history.drawable)
        #expect(history.samples.map(\.at) == [start, start.addingTimeInterval(15)])
        #expect(history.memory.allSatisfy { $0.value.rounded() == 38 })
    }

    @Test func itKeepsTheLastTenMinutesOldestFirst() {
        var history = WorkloadHistory()
        for index in 0..<60 { history.append(sample(Double(index) * 15, cpu: Double(index))) }
        #expect(history.samples.count == WorkloadHistory.capacity)
        #expect(history.samples.first?.cpu == 20 && history.samples.last?.cpu == 59)
        #expect(history.samples.map(\.at) == history.samples.map(\.at).sorted())
        // After a long gap only what is within ten minutes of the newest stays.
        history.append(sample(59 * 15 + 500, cpu: 1))
        let newest = history.samples.last?.at ?? start
        #expect(history.samples.allSatisfy { newest.timeIntervalSince($0.at) < WorkloadHistory.span })
        #expect(history.samples.count < WorkloadHistory.capacity && history.samples.last?.cpu == 1)
    }

    /// Only a machine a hub hears from now gets its samples recorded, as the row shows.
    @MainActor @Test func theHubsSamplesAreRecordedPerMachine() {
        func hub(_ hosts: [FleetHost]) -> [Machine] { [machine("h-hub", name: "hub", sessions: [], hosts: hosts)] }
        var histories = WorkloadHistory.recording(hub([
            FleetHost(hostId: "box", hostName: "box", online: true, lastSeen: "", stats: sample(0)),
            FleetHost(hostId: "air", hostName: "air", online: false, lastSeen: "", stats: sample(0)),
            FleetHost(hostId: "old", hostName: "old", online: true, lastSeen: ""),
        ]), into: [:])
        histories = WorkloadHistory.recording(hub([
            FleetHost(hostId: "box", hostName: "box", online: true, lastSeen: "", stats: sample(15)),
        ]), into: histories)
        #expect(histories["box"]?.samples.count == 2)
        #expect(histories["air"] == nil && histories["old"] == nil)
    }

    @Test func anOfflineRowSaysHowLongAgo() {
        let now = Date.now
        #expect(MachineWorkload.ago(now.addingTimeInterval(-12 * 60), now: now) == "12m ago")
        #expect(MachineWorkload.ago(now.addingTimeInterval(-10), now: now) == "just now")
    }
}

struct WorkingSessionTests {
    @Test func runningSessionsAreListedByTheMachineThatRunsThem() throws {
        var box = machine("box", name: "box", sessions: ["01A", "01B", "01C"],
                          accounts: [Account(accountId: "main", provider: "codex", label: "Pro", configDir: nil, email: nil,
                                             usage: [])])
        box.sessions[0].status = .running
        box.sessions[0].title = "Fix the flaky test"
        box.sessions[0].projectId = "github.com/acme/herder"
        box.sessions[1].status = .running
        box.sessions[1].title = "Write the release notes"
        // A session the hub keeps of a host this device has no connection to.
        var hub = machine("h-hub", name: "hub", sessions: ["02A"],
                          hosts: [FleetHost(hostId: "far", hostName: "far", online: true, lastSeen: "")])
        hub.sessions[0].hostId = "far"
        hub.sessions[0].status = .running
        hub.sessions[0].title = "Far away"
        // Its own events say its turn started, and on Claude.
        var script = Script("01A", host: "box")
        let model = script.model([created(), .sessionStatusChanged(status: .running, retryAt: nil), .turnStarted(turnId: "t1")])
        let lists = Lists(machines: [box, hub], sessions: [script.key: model])
        let working = try #require(lists.working["box"])
        #expect(working.map(\.title) == ["Fix the flaky test", "Write the release notes"])
        #expect(working[0].since == model.turnStartedAt && working[0].since != nil)
        #expect(working[0].provider == "claude" && working[0].detail == "herder · Claude")
        // Until its events load, the account says the provider, and no time is known.
        #expect(working[1].provider == "codex" && working[1].since == nil && working[1].detail == "Codex")
        // The hub's copy counts for the host that runs it, and opens as listed.
        let far = try #require(lists.working["far"])
        #expect(far.map(\.key) == [SessionKey(hostId: "h-hub", sessionId: "02A")])
        #expect(lists.working["h-hub"] == nil)
        #expect(lists.machines.first { $0.hostId == "box" }?.working == 2)
    }
}
