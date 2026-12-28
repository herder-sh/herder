//! The passkey check before a risky action (spec: docs/specs/web-app.md, "A passkey before
//! risky actions"): approving a device, a browser or a terminal's login, updating herder,
//! signing a provider account in, and deleting things. The browser asks for a passkey unless
//! one was used in the last [`WINDOW_MS`], so a run of such actions asks once.
//!
//! Every passkey signature counts, including those a machine verifies itself (an approval
//! signs its own challenge each time). The time lives in memory only, so a reload asks again.

use std::future::Future;
use std::sync::{Arc, Mutex};

use herder_protocol::CommandBody;

/// How long a passkey check covers further risky actions: 15 minutes, in milliseconds.
pub const WINDOW_MS: f64 = 15.0 * 60.0 * 1000.0;

/// Whether the web app checks for a passkey before it sends `command`: an update, a provider
/// login, or a deletion that the machine would carry out on the device's word alone.
/// Commands a machine wants a fresh assertion for whenever a person sends them (approvals,
/// secrets, revoking a device; [`CommandBody::sign`]) are not listed: the machine asks for a
/// passkey each time, and a second prompt before it would add nothing.
pub fn risky(command: &CommandBody) -> bool {
    matches!(
        command,
        CommandBody::UpdateDaemon { .. }
            | CommandBody::StartProviderLogin { .. }
            | CommandBody::AddEndpointAccount { .. }
            | CommandBody::RemoveProviderLogin { .. }
            | CommandBody::RemoveAccount { .. }
            | CommandBody::UseHubAccounts
            | CommandBody::RemoveBot { .. }
            | CommandBody::DeleteBotFact { .. }
            | CommandBody::ClearBotMemory { .. }
            | CommandBody::DeleteSchedule { .. }
            | CommandBody::DeleteSkill { .. }
            | CommandBody::RemoveProject { .. }
    )
}

/// When this browser last used a passkey, and how its latest check went.
#[derive(Debug, Default)]
struct State {
    last: Option<f64>,
    /// How many checks have asked.
    checks: u64,
    /// Why the latest check failed, if it did.
    failed: Option<String>,
}

/// When this browser last used a passkey, shared by every copy.
#[derive(Clone, Debug, Default)]
pub struct Recent {
    state: Arc<Mutex<State>>,
    /// Held while a check asks for a passkey: a browser shows one prompt at a time, so
    /// actions started together wait for the first one's check.
    checking: Arc<futures_util::lock::Mutex<()>>,
}

impl Recent {
    /// Notes a passkey used at `now`, in milliseconds since the epoch.
    pub fn signed(&self, now: f64) {
        if let Ok(mut state) = self.state.lock() {
            state.last = Some(now);
        }
    }

    /// How many checks have asked, and why the latest failed, if it did.
    fn checks(&self) -> (u64, Option<String>) {
        self.state
            .lock()
            .map(|state| (state.checks, state.failed.clone()))
            .unwrap_or_default()
    }

    /// Notes a check that asked, and why it failed, if it did.
    fn checked(&self, failed: Option<String>) {
        if let Ok(mut state) = self.state.lock() {
            state.checks += 1;
            state.failed = failed;
        }
    }

    /// Whether a passkey was used within [`WINDOW_MS`] before `now`. A clock set back past
    /// the last use doesn't count as recent.
    pub fn fresh(&self, now: f64) -> bool {
        self.state
            .lock()
            .ok()
            .and_then(|state| state.last)
            .is_some_and(|last| last <= now && now - last < WINDOW_MS)
    }

    /// Lets a risky action go ahead: at once while a passkey was used recently, as `now`
    /// tells the time, and otherwise once `check`, which asks for one, succeeds. A check that
    /// fails or is cancelled stops the action with its message. While another action's check
    /// asks, this one waits for it, and goes ahead without asking if that one passed, or
    /// stops with its message if it failed: a cancelled prompt doesn't come back for each.
    pub async fn confirm<F>(
        &self,
        now: impl Fn() -> f64,
        check: impl FnOnce() -> F,
    ) -> Result<(), String>
    where
        F: Future<Output = Result<(), String>>,
    {
        if self.fresh(now()) {
            return Ok(());
        }
        let (before, _) = self.checks();
        let _turn = self.checking.lock().await;
        if self.fresh(now()) {
            return Ok(());
        }
        if let (after, Some(failed)) = self.checks()
            && after != before
        {
            return Err(failed);
        }
        match check().await {
            Ok(()) => {
                self.checked(None);
                self.signed(now());
                Ok(())
            }
            Err(err) => {
                self.checked(Some(err.clone()));
                Err(err)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::pin::pin;
    use std::task::{Context, Poll, Waker};

    use super::*;

    const MINUTE: f64 = 60_000.0;

    /// Polls `future` until it is ready; the futures here never wait on anything outside.
    fn run<T>(future: impl Future<Output = T>) -> T {
        let mut future = pin!(future);
        let mut cx = Context::from_waker(Waker::noop());
        loop {
            if let Poll::Ready(value) = future.as_mut().poll(&mut cx) {
                return value;
            }
        }
    }

    /// A future that is pending once, as a prompt the person answers later is.
    async fn later() {
        let mut first = true;
        std::future::poll_fn(|_| {
            if std::mem::take(&mut first) {
                Poll::Pending
            } else {
                Poll::Ready(())
            }
        })
        .await;
    }

    /// `recent.confirm` at `now`, counting the checks it asks for, with `passes` deciding
    /// whether one succeeds.
    fn confirm(recent: &Recent, now: f64, asked: &Cell<u32>, passes: bool) -> Result<(), String> {
        let check = || async {
            asked.set(asked.get() + 1);
            if passes {
                Ok(())
            } else {
                Err("The passkey prompt was closed, or timed out. Try again.".to_owned())
            }
        };
        run(recent.confirm(|| now, check))
    }

    #[test]
    fn a_risky_action_asks_once_per_fifteen_minutes() {
        let (recent, asked) = (Recent::default(), Cell::new(0));
        let start = 1_000.0 * MINUTE;
        assert_eq!(confirm(&recent, start, &asked, true), Ok(()));
        assert_eq!(asked.get(), 1, "the first asks");
        assert_eq!(
            confirm(&recent, start + 14.0 * MINUTE, &asked, true),
            Ok(())
        );
        assert_eq!(asked.get(), 1, "within 15 minutes, no second prompt");
        assert_eq!(
            confirm(&recent, start + 15.0 * MINUTE, &asked, true),
            Ok(())
        );
        assert_eq!(asked.get(), 2, "after 15 minutes it asks again");
    }

    #[test]
    fn actions_started_together_ask_once() {
        let (recent, asked) = (Recent::default(), Cell::new(0));
        let check = || async {
            asked.set(asked.get() + 1);
            later().await;
            Ok(())
        };
        let both = futures_util::future::join(
            recent.confirm(|| MINUTE, check),
            recent.confirm(|| MINUTE, check),
        );
        assert_eq!(run(both), (Ok(()), Ok(())));
        assert_eq!(asked.get(), 1);
    }

    #[test]
    fn actions_waiting_on_a_cancelled_prompt_stop_with_it() {
        let (recent, asked) = (Recent::default(), Cell::new(0));
        let check = || async {
            asked.set(asked.get() + 1);
            later().await;
            Err("cancelled".to_owned())
        };
        let both = futures_util::future::join(
            recent.confirm(|| MINUTE, check),
            recent.confirm(|| MINUTE, check),
        );
        let cancelled = Err("cancelled".to_owned());
        assert_eq!(run(both), (cancelled.clone(), cancelled));
        assert_eq!(asked.get(), 1);
        // The next action, started after, asks again.
        assert!(run(recent.confirm(|| MINUTE, check)).is_err());
        assert_eq!(asked.get(), 2);
    }

    #[test]
    fn a_failed_check_stops_the_action_and_the_next_asks_again() {
        let (recent, asked) = (Recent::default(), Cell::new(0));
        assert!(confirm(&recent, 0.0, &asked, false).is_err());
        assert!(!recent.fresh(0.0));
        assert_eq!(confirm(&recent, MINUTE, &asked, true), Ok(()));
        assert_eq!(asked.get(), 2);
    }

    #[test]
    fn any_passkey_signature_counts_for_every_copy() {
        let (recent, asked) = (Recent::default(), Cell::new(0));
        // An approval, which signs its own challenge, through another copy.
        recent.clone().signed(10.0 * MINUTE);
        assert_eq!(confirm(&recent, 20.0 * MINUTE, &asked, false), Ok(()));
        assert_eq!(asked.get(), 0);
        assert_eq!(confirm(&recent, 26.0 * MINUTE, &asked, true), Ok(()));
        assert_eq!(asked.get(), 1);
    }

    #[test]
    fn updates_provider_logins_and_deletions_are_risky_and_everyday_work_is_not() {
        use herder_protocol::{AccountId, BotId, UpdateWhen};

        for command in [
            CommandBody::UpdateDaemon {
                when: UpdateWhen::Idle,
            },
            CommandBody::RemoveAccount {
                account_id: AccountId::new("work"),
            },
            CommandBody::ClearBotMemory {
                bot_id: BotId::new("slack"),
            },
            CommandBody::DeleteSkill {
                name: "review".to_owned(),
            },
        ] {
            assert!(risky(&command), "{command:?}");
        }
        for command in [
            CommandBody::ListPeople,
            CommandBody::GetSettings,
            CommandBody::PasskeyChallenge,
        ] {
            assert!(!risky(&command), "{command:?}");
        }
    }

    #[test]
    fn a_clock_set_back_does_not_count_as_recent() {
        let recent = Recent::default();
        recent.signed(60.0 * MINUTE);
        assert!(recent.fresh(70.0 * MINUTE));
        assert!(!recent.fresh(59.0 * MINUTE));
    }
}
