//! What the personal agent's line and chat take of the fleet (`docs/specs/personal-agent.md`,
//! Decided in P39.20): the agent's own session, the helpers whose requests reached the person,
//! and what [`herder_agent_line`], which decides the line, is told of them.

use std::collections::HashMap;

use herder_agent_line::{Agent, Ask, Request, Seen};
use herder_client_core::Machine;
use herder_protocol::{HostId, SessionHead, SessionId, SessionStatus};

use crate::fleet::{Place, SessionRow};
use crate::session::Session;

/// A session and the machine this browser reaches it through.
pub type Key = (HostId, SessionId);

/// The person's own agent: the newest session listed as theirs, on any machine.
pub fn listed(places: &[Place]) -> Option<&SessionRow> {
    places
        .iter()
        .flat_map(|place| &place.sessions)
        .filter(|row| row.agent)
        .max_by(|a, b| a.id.cmp(&b.id))
}

pub fn key(row: &SessionRow) -> Key {
    (row.via.clone(), SessionId::new(row.id.clone()))
}

/// The hosts of `hub` that are online, in one order: the agent can run there. The hub lists
/// its hosts anew several times a second while one works, mostly with nothing else to say.
pub fn online_hosts(hub: &Machine) -> Vec<HostId> {
    let online = hub.hosts.iter().filter(|host| host.online);
    let mut online: Vec<HostId> = online.map(|host| host.host_id.clone()).collect();
    online.sort_by(|a, b| a.as_str().cmp(b.as_str()));
    online
}

/// The helpers under `agent`, at any depth, that wait for the person.
pub fn asking_helpers(machines: &[Machine], agent: &Key) -> Vec<Key> {
    let heads = machines
        .iter()
        .find(|machine| machine.host_id == agent.0)
        .map(|machine| machine.sessions.as_slice())
        .unwrap_or_default();
    let mut asking = Vec::new();
    let mut under = vec![&agent.1];
    while let Some(parent) = under.pop() {
        let children = heads.iter().filter(|head| {
            head.parent.as_ref() == Some(parent)
                && !matches!(head.status, SessionStatus::Archived | SessionStatus::Moved)
        });
        for SessionHead {
            session_id, status, ..
        } in children
        {
            if *status == SessionStatus::NeedsYou {
                asking.push((agent.0.clone(), session_id.clone()));
            }
            under.push(session_id);
        }
    }
    asking
}

/// What the line tells of `agent` and its `helpers`, whose sessions are followed in `sessions`,
/// and what of it the person has not `seen`.
pub fn facts(
    agent: &SessionRow,
    helpers: &[Key],
    sessions: &HashMap<Key, Session>,
    seen: Option<&Seen>,
) -> Agent {
    let key = key(agent);
    let own = sessions.get(&key);
    Agent {
        status: agent.status,
        requests: own.map(|own| asks(&key, own)).unwrap_or_default(),
        helper_requests: helpers
            .iter()
            .filter_map(|key| Some(asks(key, sessions.get(key)?)))
            .flatten()
            .collect(),
        news: own.zip(seen).and_then(|(own, seen)| seen.news(&own.turns)),
        working: own.is_some_and(|own| own.turns.working()),
    }
}

/// What a session asks that waits for the person.
fn asks((host_id, session_id): &Key, session: &Session) -> Vec<Request> {
    let approvals = session.approvals.iter().filter(|a| a.to_user());
    let approvals = approvals.map(|approval| Request::Approval {
        session_id: session_id.clone(),
        since: approval.since,
    });
    let questions = session.questions.iter().filter(|q| q.to_user());
    let questions = questions.map(|question| {
        Request::Question(Ask {
            host_id: host_id.clone(),
            session_id: session_id.clone(),
            question_id: question.id.clone(),
            text: question.text.clone(),
            choices: question.choices.clone(),
            multi_select: question.multi_select,
            since: question.since,
        })
    });
    approvals.chain(questions).collect()
}

#[cfg(test)]
mod tests {
    use herder_client_core::SessionUpdate;
    use herder_protocol::{Event, EventBody, PersonId, QuestionId, Route, Timestamp, TurnId};

    use super::*;
    use crate::fleet::places;
    use crate::fleet::tests::{head, host, machine};

    fn asked(route: Route) -> Session {
        let mut session = Session::default();
        session.apply(&SessionUpdate {
            events: vec![Event {
                session_id: SessionId::new("s"),
                seq: 1,
                at: Timestamp::UNIX_EPOCH,
                by: None,
                body: EventBody::QuestionAsked {
                    question_id: QuestionId::new("q"),
                    turn_id: TurnId::new("t"),
                    text: "Which?".into(),
                    choices: Vec::new(),
                    multi_select: false,
                    routed_to: route,
                    reason: None,
                },
            }],
            streaming: Vec::new(),
        });
        session
    }

    #[test]
    fn a_hubs_hosts_are_as_before_until_one_comes_or_goes() {
        let mut hub = machine("hub", "hub");
        hub.hosts = vec![host("b", "b", true), host("a", "a", true)];
        let before = online_hosts(&hub);
        assert_eq!(before, [HostId::new("a"), HostId::new("b")]);
        hub.hosts.reverse();
        hub.hosts[0].last_seen = Timestamp::UNIX_EPOCH;
        assert_eq!(online_hosts(&hub), before);
        hub.hosts[0].online = false;
        assert_eq!(online_hosts(&hub), [HostId::new("b")]);
    }

    #[test]
    fn the_newest_of_the_persons_agents_is_theirs_with_the_helpers_that_ask() {
        let mut devbox = machine("devbox", "devbox");
        devbox.person_id = Some(PersonId::new("me"));
        let agent = |id: &str, person: &str| {
            let mut agent = head(id, None, SessionStatus::Idle, Some("Collie"));
            agent.personal_agent = Some(PersonId::new(person));
            agent
        };
        let child = |id: &str, parent: &str, status| {
            let mut child = head(id, None, status, None);
            child.parent = Some(SessionId::new(parent));
            child
        };
        devbox.sessions = vec![
            agent("01A", "me"),
            agent("01B", "me"),
            agent("01C", "someone"),
            child("01D", "01B", SessionStatus::Running),
            child("01E", "01D", SessionStatus::NeedsYou),
            child("01F", "01A", SessionStatus::NeedsYou),
        ];
        let machines = [devbox];
        let places = places(&machines);
        let row = listed(&places).expect("an agent");
        assert_eq!(row.id, "01B");
        let helper = (HostId::new("devbox"), SessionId::new("01E"));
        let helpers = [helper.clone()];
        assert_eq!(asking_helpers(&machines, &key(row)), helpers);

        // Only what reached the person counts, and it is answered in its own session.
        let of = |route| HashMap::from([(helper.clone(), asked(route))]);
        let waiting = facts(row, &helpers, &of(Route::User), None);
        let [Request::Question(ask)] = &waiting.helper_requests[..] else {
            panic!("one question: {waiting:?}");
        };
        assert_eq!(ask.session_id, SessionId::new("01E"));
        assert!(waiting.requests.is_empty());
        let waiting = facts(row, &helpers, &of(Route::Primary), None);
        assert!(waiting.helper_requests.is_empty());
    }
}
