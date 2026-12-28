//! Where a native task sits on the Tasks board (`docs/specs/agent-todos.md`, Decided in
//! P43.5), computed the same way by every app: its stage column, how many of its criteria
//! passed, and whether it needs its person, and why.

use herder_protocol::{
    LedgerCriterionState, LedgerEntry, LedgerEvidence, LedgerStatus, LedgerWait,
};

/// A stage column of the board.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TaskStage {
    /// Created, not worked on yet: status `open`.
    ToDo,
    /// Being worked on, or waiting on something: status `active` or `blocked`.
    Working,
    /// Finished and being checked by a separate checker: status `checking`.
    Checking,
    /// Done; the board shows only today's.
    Done,
}

/// The stage column `entry` sits in; `None` for a dropped task, which the board hides.
pub fn task_stage(entry: &LedgerEntry) -> Option<TaskStage> {
    match entry.spec.status {
        LedgerStatus::Open => Some(TaskStage::ToDo),
        LedgerStatus::Active | LedgerStatus::Blocked => Some(TaskStage::Working),
        LedgerStatus::Checking => Some(TaskStage::Checking),
        LedgerStatus::Done => Some(TaskStage::Done),
        LedgerStatus::Dropped => None,
    }
}

/// How many of a task's acceptance criteria passed, of how many: "3 of 4 passed".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct CheckCount {
    /// Those a checker passed.
    pub passed: u32,
    /// All of them; 0 for a task without criteria.
    pub total: u32,
}

/// How many of `entry`'s criteria passed.
pub fn check_count(entry: &LedgerEntry) -> CheckCount {
    let criteria = &entry.spec.criteria;
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    CheckCount {
        passed: count(
            criteria
                .iter()
                .filter(|criterion| criterion.state == LedgerCriterionState::Passed)
                .count(),
        ),
        total: count(criteria.len()),
    }
}

/// Why a task needs its person: the one line its card shows in the Needs you column, and the
/// button it gets.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum NeedsYou {
    /// The agent asked them a question the task waits on: Answer, with `reply_to_task`.
    Question {
        /// The latest of the task's open questions, when it wrote one.
        question: Option<String>,
    },
    /// A criterion only a person can judge: Review.
    NeedsPerson {
        /// The criterion.
        criterion: String,
        /// What the checker saw.
        evidence: Option<String>,
    },
    /// Its checks failed twice since they last replied to it: Review.
    ChecksFailed {
        /// How many failed in a row.
        failures: u32,
        /// The first criterion that failed in the latest check, when it still shows.
        criterion: Option<String>,
        /// What the checker saw for it.
        evidence: Option<String>,
    },
    /// Every criterion passed and it waits for its PR to merge: Merge.
    ReadyToMerge {
        /// How many passed, of how many: all of them.
        checks: CheckCount,
        /// The PR given as its evidence.
        pr: Option<String>,
    },
    /// The hub gave up bringing the agent back to it.
    Stalled,
}

/// Whether `entry` needs its person, and why: a question to them it waits on, a criterion
/// only they can judge, checks that failed twice, checks passed and a PR to merge, or
/// stalled, in that order. `None` for a task that does not, and for a done or dropped one.
pub fn needs_you(entry: &LedgerEntry) -> Option<NeedsYou> {
    let spec = &entry.spec;
    if matches!(spec.status, LedgerStatus::Done | LedgerStatus::Dropped) {
        return None;
    }
    if spec.status == LedgerStatus::Blocked
        && matches!(
            spec.blocked_on.as_deref(),
            Some(LedgerWait::Question { .. })
        )
    {
        return Some(NeedsYou::Question {
            question: spec.open_questions.last().cloned(),
        });
    }
    let first = |state| {
        spec.criteria
            .iter()
            .find(|criterion| criterion.state == state)
    };
    if spec.status == LedgerStatus::Checking
        && let Some(criterion) = first(LedgerCriterionState::NeedsPerson)
    {
        return Some(NeedsYou::NeedsPerson {
            criterion: criterion.text.clone(),
            evidence: criterion.evidence.clone(),
        });
    }
    if entry.check_failures >= 2 {
        let failed = first(LedgerCriterionState::Failed);
        return Some(NeedsYou::ChecksFailed {
            failures: entry.check_failures,
            criterion: failed.map(|criterion| criterion.text.clone()),
            evidence: failed.and_then(|criterion| criterion.evidence.clone()),
        });
    }
    let checks = check_count(entry);
    if spec.status == LedgerStatus::Checking
        && entry.checked_by.is_some()
        && checks.total > 0
        && checks.passed == checks.total
    {
        let pr = spec.evidence.iter().find_map(|evidence| match evidence {
            LedgerEvidence::Pr { url } => Some(url.clone()),
            _ => None,
        });
        return Some(NeedsYou::ReadyToMerge { checks, pr });
    }
    entry.stalled.then_some(NeedsYou::Stalled)
}

#[cfg(test)]
mod tests {
    use herder_protocol::{
        LedgerCriterion, LedgerEntryId, LedgerEntrySpec, LedgerKind, QuestionId, SessionId,
        Timestamp,
    };

    use super::*;

    fn criterion(text: &str, state: LedgerCriterionState) -> LedgerCriterion {
        LedgerCriterion {
            text: text.into(),
            state,
            evidence: Some(format!("saw {text}")),
        }
    }

    fn entry(status: LedgerStatus, criteria: Vec<LedgerCriterion>) -> LedgerEntry {
        let at: Timestamp = "2026-12-28T09:00:00Z".parse().unwrap();
        LedgerEntry {
            entry_id: LedgerEntryId::new("01JTASK"),
            spec: LedgerEntrySpec {
                goal: "Streamed replies keep their spaces".into(),
                sessions: Vec::new(),
                status,
                decisions: Vec::new(),
                prs: Vec::new(),
                open_questions: Vec::new(),
                from: Vec::new(),
                refs: Vec::new(),
                evidence: vec![LedgerEvidence::Pr {
                    url: "https://github.com/org/repo/pull/12".into(),
                }],
                blocked_on: None,
                kind: LedgerKind::Work,
                answer: None,
                criteria,
                area: None,
                tasks: true,
                checks: true,
            },
            created_at: at,
            updated_at: at,
            stalled: false,
            write_backs: Vec::new(),
            answered_at: None,
            seen_at: None,
            checked_by: None,
            check_failures: 0,
        }
    }

    #[test]
    fn each_status_has_its_column_and_dropped_none() {
        for (status, stage) in [
            (LedgerStatus::Open, Some(TaskStage::ToDo)),
            (LedgerStatus::Active, Some(TaskStage::Working)),
            (LedgerStatus::Blocked, Some(TaskStage::Working)),
            (LedgerStatus::Checking, Some(TaskStage::Checking)),
            (LedgerStatus::Done, Some(TaskStage::Done)),
            (LedgerStatus::Dropped, None),
        ] {
            assert_eq!(task_stage(&entry(status, Vec::new())), stage, "{status:?}");
        }
    }

    #[test]
    fn a_card_counts_its_passed_criteria() {
        let task = entry(
            LedgerStatus::Checking,
            vec![
                criterion("a", LedgerCriterionState::Passed),
                criterion("b", LedgerCriterionState::Pending),
                criterion("c", LedgerCriterionState::Passed),
                criterion("d", LedgerCriterionState::Failed),
            ],
        );
        assert_eq!(
            check_count(&task),
            CheckCount {
                passed: 2,
                total: 4
            }
        );
    }

    #[test]
    fn a_task_needs_its_person_for_each_reason_and_otherwise_not() {
        let passed = || criterion("spaces", LedgerCriterionState::Passed);
        // Being checked, nothing asked yet.
        let mut task = entry(
            LedgerStatus::Checking,
            vec![passed(), criterion("x", LedgerCriterionState::Pending)],
        );
        assert_eq!(needs_you(&task), None);

        // All passed by a checker, the PR still open.
        task.spec.criteria = vec![passed(), passed()];
        assert_eq!(needs_you(&task), None, "no checker recorded them");
        task.checked_by = Some(SessionId::new("checker"));
        assert_eq!(
            needs_you(&task),
            Some(NeedsYou::ReadyToMerge {
                checks: CheckCount {
                    passed: 2,
                    total: 2
                },
                pr: Some("https://github.com/org/repo/pull/12".into()),
            })
        );

        // A criterion only a person can judge.
        task.spec.criteria[1] = criterion("looks right", LedgerCriterionState::NeedsPerson);
        assert_eq!(
            needs_you(&task),
            Some(NeedsYou::NeedsPerson {
                criterion: "looks right".into(),
                evidence: Some("saw looks right".into()),
            })
        );

        // Failed once: back to working, the agent's to fix. Twice: the person's.
        let mut failed = entry(
            LedgerStatus::Active,
            vec![
                passed(),
                criterion("padding 16 pt", LedgerCriterionState::Failed),
            ],
        );
        failed.check_failures = 1;
        assert_eq!(needs_you(&failed), None);
        failed.check_failures = 2;
        assert_eq!(
            needs_you(&failed),
            Some(NeedsYou::ChecksFailed {
                failures: 2,
                criterion: Some("padding 16 pt".into()),
                evidence: Some("saw padding 16 pt".into()),
            })
        );

        // A question to the person comes first.
        failed.spec.status = LedgerStatus::Blocked;
        failed.spec.blocked_on = Some(Box::new(LedgerWait::Question {
            session_id: SessionId::new("agent"),
            question_id: QuestionId::new("question-1"),
        }));
        failed.spec.open_questions = vec!["Direct offer first, or the quiz?".into()];
        assert_eq!(
            needs_you(&failed),
            Some(NeedsYou::Question {
                question: Some("Direct offer first, or the quiz?".into()),
            })
        );

        // Stalled, and a done task never.
        let mut stalled = entry(LedgerStatus::Open, Vec::new());
        stalled.stalled = true;
        assert_eq!(needs_you(&stalled), Some(NeedsYou::Stalled));
        stalled.spec.status = LedgerStatus::Done;
        assert_eq!(needs_you(&stalled), None);
    }
}
