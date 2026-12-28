//! The areas of herder projects in the hub's database (`docs/specs/agent-todos.md`, Decided
//! in P43.5), and how a tracker item is routed to one.
//!
//! A project's areas are rewritten whole on each change, in one transaction: a project holds
//! [`MAX_PROJECT_AREAS`] at most, and that keeps the order and the one default together.

use std::collections::HashMap;

use herder_protocol::{
    AreaId, AreaLink, ErrorCode, ErrorInfo, MAX_AREA_NAME_CHARS, MAX_PROJECT_AREAS, ProjectArea,
    ProjectAreaChange, ProjectId, Tracker,
};
use rusqlite::{Row, params};
use serde::{Deserialize, Serialize};

use super::{HubStore, Result};

/// Where a tracker item sits on its tracker, which routes it to an area: its Basecamp to-do
/// list, or its Jira components and labels.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackerPlace {
    /// The Basecamp to-do list (or group of one) it is in, by id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list: Option<String>,
    /// Its Jira components.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<String>,
    /// Its Jira labels.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
}

/// The area of `areas`, one project's in order, that an item of `tracker` at `place` goes
/// into: the first area not archived that links its place, else the default; `None` while the
/// project has no area that is not archived.
pub fn area_for(areas: &[ProjectArea], tracker: Tracker, place: &TrackerPlace) -> Option<AreaId> {
    let linked = |link: &AreaLink| match (tracker, link) {
        (Tracker::Basecamp, AreaLink::BasecampList { list_id }) => {
            place.list.as_deref() == Some(list_id.as_str())
        }
        (Tracker::Jira, AreaLink::JiraComponent { name }) => place.components.contains(name),
        (Tracker::Jira, AreaLink::JiraLabel { name }) => place.labels.contains(name),
        _ => false,
    };
    let live = || areas.iter().filter(|area| !area.archived);
    live()
        .find(|area| area.links.iter().any(linked))
        .or_else(|| live().find(|area| area.default))
        .map(|area| area.area_id.clone())
}

const AREAS: &str = "SELECT area_id, name, is_default, archived, links, project_id
     FROM project_areas";

fn area_from_row(row: &Row<'_>) -> rusqlite::Result<ProjectArea> {
    let links: String = row.get(4)?;
    Ok(ProjectArea {
        area_id: AreaId::new(row.get::<_, String>(0)?),
        name: row.get(1)?,
        default: row.get(2)?,
        archived: row.get(3)?,
        // A link this build cannot read is left out, as on the wire.
        links: serde_json::from_str::<Vec<serde_json::Value>>(&links)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|link| serde_json::from_value(link).ok())
            .collect(),
    })
}

impl HubStore {
    /// `project`'s areas, archived ones included, in its order.
    pub fn project_areas(&self, project: &ProjectId) -> Result<Vec<ProjectArea>> {
        Ok(self
            .conn
            .prepare_cached(&format!(
                "{AREAS} WHERE project_id = ?1 ORDER BY position, rowid"
            ))?
            .query_map([project.as_str()], area_from_row)?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// Every project's areas, each in its order.
    pub fn all_project_areas(&self) -> Result<HashMap<ProjectId, Vec<ProjectArea>>> {
        let mut all: HashMap<ProjectId, Vec<ProjectArea>> = HashMap::new();
        let mut statement = self
            .conn
            .prepare_cached(&format!("{AREAS} ORDER BY project_id, position, rowid"))?;
        let rows = statement.query_map([], |row| {
            Ok((
                ProjectId::new(row.get::<_, String>(5)?),
                area_from_row(row)?,
            ))
        })?;
        for row in rows {
            let (project, area) = row?;
            all.entry(project).or_default().push(area);
        }
        Ok(all)
    }

    /// The area `area` names, with its project; `None` for none.
    pub fn project_area(&self, area: &AreaId) -> Result<Option<(ProjectId, ProjectArea)>> {
        use rusqlite::OptionalExtension;
        Ok(self
            .conn
            .prepare_cached(&format!("{AREAS} WHERE area_id = ?1"))?
            .query_row([area.as_str()], |row| {
                Ok((
                    ProjectId::new(row.get::<_, String>(5)?),
                    area_from_row(row)?,
                ))
            })
            .optional()?)
    }

    /// Applies `change` to `project`'s areas, answering them as they are then, or why it is
    /// refused, changing nothing. Archiving an area moves its tasks, anyone's, to the default.
    pub fn change_project_area(
        &mut self,
        project: &ProjectId,
        change: ProjectAreaChange,
    ) -> Result<std::result::Result<Vec<ProjectArea>, ErrorInfo>> {
        let mut areas = self.project_areas(project)?;
        let moved = match changed(&mut areas, change) {
            Ok(moved) => moved,
            Err(error) => return Ok(Err(error)),
        };
        let tx = self.conn.transaction()?;
        tx.prepare_cached("DELETE FROM project_areas WHERE project_id = ?1")?
            .execute([project.as_str()])?;
        for (position, area) in areas.iter().enumerate() {
            tx.prepare_cached(
                "INSERT INTO project_areas (area_id, project_id, name, position, is_default,
                    archived, links)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?
            .execute(params![
                area.area_id.as_str(),
                project.as_str(),
                area.name,
                position,
                area.default,
                area.archived,
                serde_json::to_string(&area.links)?,
            ])?;
        }
        if let Some((from, to)) = moved {
            tx.prepare_cached("UPDATE ledger_entries SET area_id = ?2 WHERE area_id = ?1")?
                .execute(params![from.as_str(), to.as_ref().map(AreaId::as_str)])?;
        }
        tx.commit()?;
        Ok(Ok(areas))
    }
}

/// An area archived, whose tasks move, and the default they move to, if any.
type Moved = Option<(AreaId, Option<AreaId>)>;

/// Applies `change` to `areas`, one project's in order: the area whose tasks move, and where
/// to, or why it is refused.
fn changed(
    areas: &mut Vec<ProjectArea>,
    change: ProjectAreaChange,
) -> std::result::Result<Moved, ErrorInfo> {
    let find = |areas: &[ProjectArea], id: &AreaId| {
        areas
            .iter()
            .position(|area| area.area_id == *id)
            .ok_or_else(|| refused(ErrorCode::NotFound, format!("the project has no area {id}")))
    };
    let named = |areas: &[ProjectArea], name: &str, except: Option<&AreaId>| {
        let name = area_name(name)?;
        let taken = areas.iter().any(|area| {
            Some(&area.area_id) != except && area.name.to_lowercase() == name.to_lowercase()
        });
        if taken {
            return Err(refused(
                ErrorCode::Conflict,
                format!("the project has an area named {name} already"),
            ));
        }
        Ok(name)
    };
    let mut moved = None;
    match change {
        ProjectAreaChange::Add { name } => {
            let name = named(areas, &name, None)?;
            if areas.len() >= MAX_PROJECT_AREAS {
                return Err(bad_request(format!(
                    "a project holds {MAX_PROJECT_AREAS} areas at most, archived ones included"
                )));
            }
            let default = !areas.iter().any(|area| area.default);
            areas.push(ProjectArea {
                area_id: AreaId::new(ulid::Ulid::generate().to_string()),
                name,
                default,
                archived: false,
                links: Vec::new(),
            });
        }
        ProjectAreaChange::Rename { area_id, name } => {
            let at = find(areas, &area_id)?;
            areas[at].name = named(areas, &name, Some(&area_id))?;
        }
        ProjectAreaChange::Move { area_id, position } => {
            let at = find(areas, &area_id)?;
            let area = areas.remove(at);
            let to = usize::try_from(position).map_or(areas.len(), |to| to.min(areas.len()));
            areas.insert(to, area);
        }
        ProjectAreaChange::Archive { area_id } => {
            let at = find(areas, &area_id)?;
            if !areas[at].archived {
                let others = areas
                    .iter()
                    .any(|area| area.area_id != area_id && !area.archived);
                if areas[at].default && others {
                    return Err(bad_request(
                        "the default area is archived only as the last one: make another area \
                         the default first"
                            .into(),
                    ));
                }
                areas[at].archived = true;
                areas[at].default = false;
                let default = areas
                    .iter()
                    .find(|area| area.default)
                    .map(|area| area.area_id.clone());
                moved = Some((area_id, default));
            }
        }
        ProjectAreaChange::Restore { area_id } => {
            let at = find(areas, &area_id)?;
            areas[at].archived = false;
            if !areas.iter().any(|area| area.default) {
                areas[at].default = true;
            }
        }
        ProjectAreaChange::SetDefault { area_id } => {
            let at = find(areas, &area_id)?;
            if areas[at].archived {
                return Err(bad_request(
                    "an archived area is never the default: restore it first".into(),
                ));
            }
            for area in areas.iter_mut() {
                area.default = area.area_id == area_id;
            }
        }
        ProjectAreaChange::SetLinks { area_id, links } => {
            let at = find(areas, &area_id)?;
            let mut links: Vec<AreaLink> = links
                .into_iter()
                .map(link)
                .collect::<std::result::Result<_, _>>()?;
            links.dedup();
            let taken = areas.iter().find(|area| {
                area.area_id != area_id && area.links.iter().any(|link| links.contains(link))
            });
            if let Some(other) = taken {
                return Err(refused(
                    ErrorCode::Conflict,
                    format!(
                        "a link of these goes into {} already: a tracker place routes to one \
                         area",
                        other.name
                    ),
                ));
            }
            areas[at].links = links;
        }
    }
    Ok(moved)
}

/// `link` with its id or name trimmed, which must not be empty.
fn link(link: AreaLink) -> std::result::Result<AreaLink, ErrorInfo> {
    let (link, empty) = match link {
        AreaLink::BasecampList { list_id } => {
            let list_id = list_id.trim().to_owned();
            let empty = list_id.is_empty();
            (AreaLink::BasecampList { list_id }, empty)
        }
        AreaLink::JiraComponent { name } => {
            let name = name.trim().to_owned();
            let empty = name.is_empty();
            (AreaLink::JiraComponent { name }, empty)
        }
        AreaLink::JiraLabel { name } => {
            let name = name.trim().to_owned();
            let empty = name.is_empty();
            (AreaLink::JiraLabel { name }, empty)
        }
    };
    if empty {
        return Err(bad_request(
            "an area's link names its Basecamp list, Jira component or label".into(),
        ));
    }
    Ok(link)
}

/// `name` as an area's name: one line of at most [`MAX_AREA_NAME_CHARS`].
fn area_name(name: &str) -> std::result::Result<String, ErrorInfo> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        return Err(bad_request("an area's name cannot be empty".into()));
    }
    let chars = name.chars().count();
    if chars > MAX_AREA_NAME_CHARS {
        return Err(bad_request(format!(
            "an area's name is {MAX_AREA_NAME_CHARS} characters at most; this one has {chars}"
        )));
    }
    Ok(name)
}

fn bad_request(message: String) -> ErrorInfo {
    refused(ErrorCode::BadRequest, message)
}

fn refused(code: ErrorCode, message: String) -> ErrorInfo {
    ErrorInfo { code, message }
}

#[cfg(test)]
mod tests {
    use herder_protocol::{
        LedgerEntry, LedgerEntryId, LedgerEntrySpec, LedgerKind, LedgerStatus, Timestamp, UserId,
    };

    use super::*;

    fn project() -> ProjectId {
        ProjectId::new("github.com/org/app")
    }

    fn change(
        store: &mut HubStore,
        change: ProjectAreaChange,
    ) -> Result<Vec<ProjectArea>, ErrorCode> {
        store
            .change_project_area(&project(), change)
            .unwrap()
            .map_err(|error| error.code)
    }

    fn add(store: &mut HubStore, name: &str) -> AreaId {
        let areas = change(store, ProjectAreaChange::Add { name: name.into() }).unwrap();
        areas.last().unwrap().area_id.clone()
    }

    fn names(areas: &[ProjectArea]) -> Vec<&str> {
        areas.iter().map(|area| area.name.as_str()).collect()
    }

    fn task(store: &mut HubStore, id: &str, area: &AreaId) {
        let at = Timestamp::now();
        let entry = LedgerEntry {
            entry_id: LedgerEntryId::new(id),
            spec: LedgerEntrySpec {
                goal: "Fix it".into(),
                sessions: Vec::new(),
                status: LedgerStatus::Active,
                decisions: Vec::new(),
                prs: Vec::new(),
                open_questions: Vec::new(),
                from: Vec::new(),
                refs: Vec::new(),
                evidence: Vec::new(),
                blocked_on: None,
                kind: LedgerKind::Work,
                answer: None,
                criteria: Vec::new(),
                area: Some(area.clone()),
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
        };
        assert!(store.put_ledger_entry(&UserId::new(id), &entry).unwrap());
    }

    fn area_of(store: &HubStore, id: &str) -> Option<AreaId> {
        store
            .ledger_entry(&UserId::new(id), &LedgerEntryId::new(id))
            .unwrap()
            .unwrap()
            .spec
            .area
    }

    #[test]
    fn a_projects_areas_keep_their_order_and_one_default() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = HubStore::open(dir.path().join("hub.db")).unwrap();
        assert!(store.project_areas(&project()).unwrap().is_empty());
        let bugs = add(&mut store, " Bugs ");
        let design = add(&mut store, "Design");
        let support = add(&mut store, "Support");
        let areas = store.project_areas(&project()).unwrap();
        assert_eq!(names(&areas), ["Bugs", "Design", "Support"]);
        assert!(
            areas[0].default && !areas[1].default,
            "the first is the default"
        );
        assert_eq!(
            change(
                &mut store,
                ProjectAreaChange::Add {
                    name: "bugs".into()
                }
            ),
            Err(ErrorCode::Conflict)
        );
        assert_eq!(
            change(&mut store, ProjectAreaChange::Add { name: "  ".into() }),
            Err(ErrorCode::BadRequest)
        );
        let moved = change(
            &mut store,
            ProjectAreaChange::Move {
                area_id: support.clone(),
                position: 0,
            },
        )
        .unwrap();
        assert_eq!(names(&moved), ["Support", "Bugs", "Design"]);
        let renamed = change(
            &mut store,
            ProjectAreaChange::Rename {
                area_id: design.clone(),
                name: "UX".into(),
            },
        )
        .unwrap();
        assert_eq!(names(&renamed), ["Support", "Bugs", "UX"]);
        let defaulted = change(
            &mut store,
            ProjectAreaChange::SetDefault {
                area_id: design.clone(),
            },
        )
        .unwrap();
        assert_eq!(defaulted.iter().filter(|area| area.default).count(), 1);
        assert!(defaulted[2].default);
        // The default is archived only as the last area.
        assert_eq!(
            change(
                &mut store,
                ProjectAreaChange::Archive {
                    area_id: design.clone()
                }
            ),
            Err(ErrorCode::BadRequest)
        );
        change(
            &mut store,
            ProjectAreaChange::Archive {
                area_id: bugs.clone(),
            },
        )
        .unwrap();
        assert_eq!(
            change(
                &mut store,
                ProjectAreaChange::SetDefault {
                    area_id: bugs.clone()
                }
            ),
            Err(ErrorCode::BadRequest),
            "an archived area is never the default"
        );
        let restored = change(
            &mut store,
            ProjectAreaChange::Restore {
                area_id: bugs.clone(),
            },
        )
        .unwrap();
        assert!(!restored[1].archived && !restored[1].default);
        assert_eq!(
            change(
                &mut store,
                ProjectAreaChange::Rename {
                    area_id: AreaId::new("nowhere"),
                    name: "X".into()
                }
            ),
            Err(ErrorCode::NotFound)
        );
        // Another project's areas are its own.
        assert!(
            store
                .project_areas(&ProjectId::new("github.com/org/other"))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn archiving_an_area_moves_its_tasks_to_the_default() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = HubStore::open(dir.path().join("hub.db")).unwrap();
        let bugs = add(&mut store, "Bugs");
        let design = add(&mut store, "Design");
        task(&mut store, "ada", &design);
        task(&mut store, "bob", &design);
        task(&mut store, "cy", &bugs);
        change(
            &mut store,
            ProjectAreaChange::Archive {
                area_id: design.clone(),
            },
        )
        .unwrap();
        assert_eq!(area_of(&store, "ada"), Some(bugs.clone()));
        assert_eq!(area_of(&store, "bob"), Some(bugs.clone()));
        assert_eq!(area_of(&store, "cy"), Some(bugs.clone()));
        // The last area archived leaves its tasks in none, and restored it is the default.
        change(
            &mut store,
            ProjectAreaChange::Archive {
                area_id: bugs.clone(),
            },
        )
        .unwrap();
        assert_eq!(area_of(&store, "ada"), None);
        let restored = change(&mut store, ProjectAreaChange::Restore { area_id: bugs }).unwrap();
        assert!(restored[0].default);
    }

    #[test]
    fn a_tracker_item_goes_to_the_area_linking_its_place_else_the_default() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = HubStore::open(dir.path().join("hub.db")).unwrap();
        assert_eq!(area_for(&[], Tracker::Jira, &TrackerPlace::default()), None);
        let support = add(&mut store, "Support");
        let design = add(&mut store, "Design");
        let bugs = add(&mut store, "Bugs");
        let link = |store: &mut HubStore, area_id: &AreaId, links: Vec<AreaLink>| {
            change(
                store,
                ProjectAreaChange::SetLinks {
                    area_id: area_id.clone(),
                    links,
                },
            )
        };
        link(
            &mut store,
            &design,
            vec![
                AreaLink::BasecampList {
                    list_id: " 7 ".into(),
                },
                AreaLink::JiraComponent {
                    name: "Design system".into(),
                },
            ],
        )
        .unwrap();
        link(
            &mut store,
            &bugs,
            vec![AreaLink::JiraLabel { name: "bug".into() }],
        )
        .unwrap();
        // A place routes to one area.
        assert_eq!(
            link(
                &mut store,
                &support,
                vec![AreaLink::JiraLabel { name: "bug".into() }]
            ),
            Err(ErrorCode::Conflict)
        );
        assert_eq!(
            link(
                &mut store,
                &support,
                vec![AreaLink::JiraLabel { name: " ".into() }]
            ),
            Err(ErrorCode::BadRequest)
        );
        let areas = store.project_areas(&project()).unwrap();
        let basecamp = |list: &str| TrackerPlace {
            list: Some(list.into()),
            ..TrackerPlace::default()
        };
        let jira = |components: &[&str], labels: &[&str]| TrackerPlace {
            list: None,
            components: components.iter().map(|c| (*c).to_owned()).collect(),
            labels: labels.iter().map(|l| (*l).to_owned()).collect(),
        };
        assert_eq!(
            area_for(&areas, Tracker::Basecamp, &basecamp("7")),
            Some(design.clone())
        );
        assert_eq!(
            area_for(&areas, Tracker::Basecamp, &basecamp("8")),
            Some(support.clone())
        );
        assert_eq!(
            area_for(&areas, Tracker::Jira, &jira(&["Design system"], &[])),
            Some(design.clone())
        );
        assert_eq!(
            area_for(&areas, Tracker::Jira, &jira(&[], &["bug"])),
            Some(bugs.clone())
        );
        assert_eq!(
            area_for(&areas, Tracker::Jira, &jira(&["Backend"], &["infra"])),
            Some(support.clone()),
            "an unlinked item goes to the default"
        );
        // A Basecamp list id never matches a Jira item, nor the other way round.
        assert_eq!(
            area_for(&areas, Tracker::Jira, &basecamp("7")),
            Some(support.clone())
        );
        // An archived area routes nothing: its items go to the default.
        change(&mut store, ProjectAreaChange::Archive { area_id: design }).unwrap();
        let areas = store.project_areas(&project()).unwrap();
        assert_eq!(
            area_for(&areas, Tracker::Basecamp, &basecamp("7")),
            Some(support)
        );
        let all = store.all_project_areas().unwrap();
        assert_eq!(all[&project()].len(), 3);
    }
}
