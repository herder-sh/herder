//! The areas of a herder project on a hub (`docs/specs/agent-todos.md`, Decided in P43.5):
//! the parts of a project, such as Support, Design or Bugs, that its tasks belong to. Each
//! has its own lane on the Tasks board.
//!
//! A project's areas are kept in order, and exactly one of those not archived is its default
//! while any is not. An area's links route the tracker items imported into the project: a
//! Basecamp to-do list, or a Jira component or label. An item no area links goes to the
//! default. Read with `list_project_areas`, changed with `change_project_area`.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::AreaId;

/// Most areas one project holds, archived ones included.
pub const MAX_PROJECT_AREAS: usize = 50;

/// Most characters of an area's name, on one line.
pub const MAX_AREA_NAME_CHARS: usize = 40;

/// One area of a herder project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProjectArea {
    /// The area.
    pub area_id: AreaId,
    /// Its name: one line, unique within its project.
    pub name: String,
    /// Whether it is its project's default, where tracker items no area links go, and the
    /// tasks of an area archived. Never an archived area.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub default: bool,
    /// Whether it is archived: off the board, and its tasks moved to the default.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub archived: bool,
    /// The tracker places whose new items go into it. A link this build cannot read, such as
    /// one to a tracker newer than it, is left out.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "crate::personal_agent::readable"
    )]
    pub links: Vec<AreaLink>,
}

/// A tracker place whose items go into an area. Within a project, each place links one area
/// at most.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AreaLink {
    /// A Basecamp to-do list, by its id, as `list_tracker_projects` names it.
    BasecampList {
        /// The list's id.
        list_id: String,
    },
    /// A Jira component, by its name.
    JiraComponent {
        /// The component.
        name: String,
    },
    /// A Jira label.
    JiraLabel {
        /// The label.
        name: String,
    },
}

/// A change to a project's areas, with `change_project_area`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "change", rename_all = "snake_case")]
pub enum ProjectAreaChange {
    /// Add an area at the end; the project's first is its default.
    Add {
        /// Its name.
        name: String,
    },
    /// Rename an area.
    Rename {
        /// The area.
        area_id: AreaId,
        /// Its new name.
        name: String,
    },
    /// Move an area to `position` in the project's order, from 0; past the end is last.
    Move {
        /// The area.
        area_id: AreaId,
        /// Where it goes.
        position: u32,
    },
    /// Archive an area: its tasks move to the default. The default is archived only as the
    /// last area not archived, and its tasks are then in none.
    Archive {
        /// The area.
        area_id: AreaId,
    },
    /// Restore an archived area; it becomes the default when no other area is.
    Restore {
        /// The area.
        area_id: AreaId,
    },
    /// Make an area that is not archived the project's default.
    SetDefault {
        /// The area.
        area_id: AreaId,
    },
    /// Replace an area's links.
    SetLinks {
        /// The area.
        area_id: AreaId,
        /// Every link of it.
        links: Vec<AreaLink>,
    },
}
