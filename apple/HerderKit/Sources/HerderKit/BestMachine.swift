import Foundation
import Herder

/// A new session on the best machine (`docs/specs/personal-agent.md`, It runs on the best
/// machine): a project's draft leaves the machine to its hub, by default while one is connected.
/// The hub picks one of your machines marked 24/7, or any of yours while none is, with the
/// project cloned and an account of the provider with room, and creates the session there as you.
/// The draft follows the request in the hub's `placements`, which the client keeps on the
/// hub's `Machine`, until it is placed.
enum BestMachine {
    /// The machine menu's option for it; no host id is ever this.
    static let optionId = "herder.best-machine"
    /// What the machine menu says under it: where the hub puts it.
    static let detail = "On your 24/7 machines"

    /// The connected hub that places sessions; the first, with several.
    static func hub(in machines: [Machine]) -> Machine? {
        machines.first { !$0.hosts.isEmpty && $0.connection == .connected }
    }

    /// The last herder whose hub ignores a request's images and files.
    static let lastWithoutAttachments = "0.32.0"

    /// Whether `hub` sends a request's images and files on; an older one would start the
    /// session without them.
    static func takesAttachments(_ hub: Machine) -> Bool {
        hub.herderVersion.map { ProviderVersions.version($0, isNewerThan: lastWithoutAttachments) } ?? false
    }

    /// Your own requests still waiting or starting, as your hub lists them.
    static func pending(in machines: [Machine]) -> [Placement] {
        guard let hub = hub(in: machines) else { return [] }
        return hub.placements.filter { placement in
            if case .placed = placement.state { return false }
            return placement.personId == hub.personId
        }
    }

    /// The draft that follows `placement`, a request sent from another of your devices.
    static func draft(following placement: Placement, on hostId: HostId) -> Draft {
        Draft(hostId: hostId, projectId: placement.projectId, token: following + placement.placementId)
    }

    /// The request from another of your devices that `draft` follows.
    static func followed(by draft: Draft) -> PlacementId? {
        guard let token = draft.token, token.hasPrefix(following) else { return nil }
        return PlacementId(token.dropFirst(following.count))
    }

    private static let following = "placement:"

    /// `placement` as the hub's `placements` last said, else as it was.
    static func latest(_ placement: Placement, in machines: [Machine]) -> Placement {
        hub(in: machines)?.placements.first { $0.placementId == placement.placementId } ?? placement
    }

    /// The session, once placed: on its machine when this device is paired with it, else
    /// through the hub, which lists every host's sessions.
    static func session(of placement: Placement, in machines: [Machine]) -> SessionKey? {
        guard case .placed(let hostId, let sessionId) = placement.state else { return nil }
        let through = machines.contains { $0.hostId == hostId } ? hostId : hub(in: machines)?.hostId ?? hostId
        return SessionKey(hostId: through, sessionId: sessionId)
    }

    /// What the draft says while it waits for its session, and whether it can still be
    /// cancelled: only a request still waiting can.
    static func status(of placement: Placement?, in machines: [Machine]) -> (text: String, waiting: Bool) {
        switch placement?.state {
        case nil: ("Finding the best machine…", false)
        case .waiting(_, let message): ("Waiting: \(message)", true)
        case .starting(let hostId), .placed(let hostId, _):
            ("Starting a session on \(name(of: hostId, in: machines))…", false)
        }
    }

    /// A machine's name: a paired one's, else as a hub lists it, else its id.
    static func name(of hostId: HostId, in machines: [Machine]) -> String {
        machines.first { $0.hostId == hostId }?.name
            ?? machines.lazy.flatMap(\.hosts).first { $0.hostId == hostId }?.hostName
            ?? hostId
    }
}

/// A request of yours for a session on the best machine, for its row in the lists: its draft
/// follows it and can cancel it.
struct AwaitedSession: Identifiable, Equatable {
    let id: String
    let draft: Draft
    /// Empty for one sent from another of your devices.
    let prompt: String
    /// Once a connected hub lists it.
    let placement: Placement?
}

extension Fleet {
    /// Your requests for the best machine whose sessions are not there yet: those sent from
    /// here, then those from your other devices.
    func awaited(in drafts: PromptDrafts = .shared) -> [AwaitedSession] {
        let pending = BestMachine.pending(in: machines)
        let here = drafts.sent.compactMap { held -> AwaitedSession? in
            guard let request = held.request, let draft = held.draft,
                  !sending.contains(request.id) else { return nil }
            return AwaitedSession(id: request.id, draft: draft, prompt: held.text,
                                  placement: pending.first { $0.placementId == request.placement })
        }
        // One just sent from here can be listed before the hub's answer names it.
        let unanswered = Set(drafts.sent.filter { $0.request.map { $0.placement == nil && placing[$0.id] != nil } == true }
            .compactMap { $0.draft?.projectId })
        let elsewhere = pending.filter {
            drafts.request(of: $0.placementId) == nil && !unanswered.contains($0.projectId)
        }.map { placement in
            let hostId = Draft.inProject(placement.projectId, fleet: self)?.hostId ?? ""
            return AwaitedSession(id: placement.placementId, draft: BestMachine.draft(following: placement, on: hostId),
                                  prompt: "", placement: placement)
        }
        return here + elsewhere
    }

    /// Asks `hub` for a session on the best machine from a draft, in the background, so the
    /// draft is free to close meanwhile. What was sent is held in `drafts` until the session is
    /// placed (`settlePlacements`); a refusal puts it back in the draft, and is toasted.
    func place(
        _ spec: PlacementSpec, from draft: Draft, on hub: HostId, choices: PromptDrafts.Content.Choices? = nil,
        drafts: PromptDrafts = .shared
    ) -> Task<Result<Placement, any Error>, Never> {
        let id = drafts.hold(PromptDrafts.Content(text: spec.prompt ?? "", images: spec.images, files: spec.files,
                                                  choices: choices),
                             from: draft, for: hub)
        let request = Task<Result<Placement, any Error>, Never> {
            defer { placing[id] = nil }
            do {
                let result = try await client.send(hostId: hub, command: .placeSession(spec: spec))
                guard case .placement(let placement) = result else {
                    throw HerderError.Local(detail: "the hub did not take the request")
                }
                drafts.took(placement.placementId, for: id)
                return .success(placement)
            } catch {
                drafts.putBack(id)
                toast = .failure("Could not ask for a session on the best machine", error)
                return .failure(error)
            }
        }
        placing[id] = request
        return request
    }

    /// The request sent from the draft kept by `key` that is on its way to the hub.
    func placing(from key: String, drafts: PromptDrafts = .shared)
        -> (id: String, answer: Task<Result<Placement, any Error>, Never>)? {
        for (id, answer) in placing where drafts.requests[id]?.draftKey == key { return (id, answer) }
        return nil
    }

    /// Stops `hub` waiting for a machine for the request `id`, and puts what it was sent with
    /// back in its draft. False when it waits no more, as a machine starts it.
    func cancelPlacement(
        _ id: PlacementId, on hub: HostId, drafts: PromptDrafts = .shared
    ) async throws -> Bool {
        cancellingPlacements.insert(id)
        defer { cancellingPlacements.remove(id) }
        do {
            _ = try await client.send(hostId: hub, command: .cancelPlacement(placementId: id))
        } catch HerderError.Rejected(let info) where info.code == .notFound {
            // It is starting, or a hub that restarted has forgotten it.
            if try await listedPlacements(on: hub).contains(where: { $0.placementId == id }) { return false }
        }
        // One picked up from another of your devices left nothing here.
        if let request = drafts.request(of: id) { drafts.putBack(request.id) }
        return true
    }

    /// Takes in what became of the requests held in `drafts`: one placed is done with, and one
    /// its hub no longer has goes back in its draft, as does one the app quit on before the hub, or
    /// the machine it was to start on, answered. Those may have started, so the toast says to look first.
    func settlePlacements(in drafts: PromptDrafts = .shared) {
        for request in drafts.requests.values where !isMoving(request) {
            guard let placement = request.placement, let hub = machines.first(where: { $0.hostId == request.hub }) else {
                giveBack(request, in: drafts)
                continue
            }
            if let listed = hub.placements.first(where: { $0.placementId == placement }) {
                if case .placed = listed.state { drafts.placed(request.id) }
                continue
            }
            // A hub just connected has not sent its list yet, so it is asked.
            guard hub.connection == .connected, askingPlacements.insert(placement).inserted else { continue }
            Task {
                defer { askingPlacements.remove(placement) }
                guard let listed = try? await listedPlacements(on: hub.hostId) else { return }
                settle(placement, listed: listed, in: drafts)
            }
        }
    }

    /// Puts what the request `id` was sent with back in its draft, unless `listed`, all its hub
    /// has, still has it.
    func settle(_ id: PlacementId, listed: [Placement], in drafts: PromptDrafts) {
        guard let request = drafts.request(of: id), !isMoving(request),
              !listed.contains(where: { $0.placementId == id }) else { return }
        giveBack(request, in: drafts)
    }

    /// Whether `request` is on its way to the hub or its machine, or its cancel is.
    private func isMoving(_ request: PromptDrafts.Content.Request) -> Bool {
        placing[request.id] != nil || sending.contains(request.id)
            || request.placement.map(cancellingPlacements.contains) == true
    }

    private func giveBack(_ request: PromptDrafts.Content.Request, in drafts: PromptDrafts) {
        drafts.putBack(request.id)
        toast = Toast(text: "Your message is back in its draft",
                      detail: "herder can’t tell what became of the session it was to start. "
                          + "Check that it has not started already before you send it again.",
                      failed: true)
    }

    /// Every request `hub` has, waiting or placed in the last ten minutes.
    private func listedPlacements(on hub: HostId) async throws -> [Placement] {
        guard case .placements(let placements) = try await client.send(hostId: hub, command: .listPlacements) else {
            throw HerderError.Local(detail: "the hub did not list its requests")
        }
        return placements
    }
}
