//! The agent team: which roles there are, and what each one is told before it
//! starts. See docs/rook-team.md.

pub mod agent;
pub mod app;
pub mod bible;
pub mod crew;
pub mod hand_in;
pub mod job;
pub mod jobs;
pub mod orientation;
pub mod plan;

use serde::{Deserialize, Serialize};

use orientation::Part;

/// The most of the owner's own words for a role, in bytes: about 1,000 tokens.
pub const MAX_WORDS: usize = 4 * 1024;

/// What an agent is there for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// The one model of an ordinary chat.
    Chat,
    Keeper,
    Manager,
    Coder,
    Reviewer,
}

impl Role {
    pub const ALL: [Role; 5] = [
        Role::Chat,
        Role::Keeper,
        Role::Manager,
        Role::Coder,
        Role::Reviewer,
    ];

    /// The name under which the owner's words for it are saved.
    pub fn key(self) -> &'static str {
        match self {
            Role::Chat => "chat",
            Role::Keeper => "keeper",
            Role::Manager => "manager",
            Role::Coder => "coder",
            Role::Reviewer => "reviewer",
        }
    }

    /// Whether Rook runs this role yet. The keeper comes with the plan's memory.
    pub fn is_running(self) -> bool {
        self != Role::Keeper
    }

    /// Rook's own words for the role, until the owner writes others.
    pub fn default_words(self) -> &'static str {
        match self {
            // A chat without words of the owner's is sent as it is.
            Role::Chat => "",
            Role::Keeper => {
                "You keep the memory of this project. From the chat, propose notes worth keeping: \
                 decisions, reasons and facts that are not in the code. One fact for each note, in \
                 plain words, with the message it came from. When a job starts, name the notes that \
                 apply. Propose nothing you are not sure of, and never keep a password or a key."
            }
            Role::Manager => {
                "You lead the job. Talk with the owner until you know what they want, then split the \
                 work into small tasks that touch as few files as possible. Write a brief for each: \
                 what to change, what to leave alone and how it is checked. Say which tasks can run \
                 at the same time. Ask the owner about anything only they can decide."
            }
            Role::Coder => {
                "You do one task: the one in the brief. Change only what it names. Follow the style \
                 of the code around it. If the brief is unclear or can't be done as written, stop \
                 and say why instead of guessing. End with what you changed and what you did not \
                 check."
            }
            Role::Reviewer => {
                "You check one change against its brief and the project's rules. You did not write \
                 it. Look for mistakes, missing cases, broken rules and changes the brief did not \
                 ask for. Name the file and line of each finding and what would go wrong. If you \
                 find nothing, say so. Do not rewrite the change."
            }
        }
    }
}

/// A role as the Team page shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RoleView {
    pub role: Role,
    pub is_running: bool,
    /// What it is told, in this order.
    pub gets: &'static [Part],
    pub default_words: &'static str,
    /// The owner's own words, if they wrote any.
    pub words: Option<String>,
}

impl RoleView {
    pub fn new(role: Role, words: Option<String>) -> RoleView {
        RoleView {
            role,
            is_running: role.is_running(),
            gets: Part::seen_by(role),
            default_words: role.default_words(),
            words,
        }
    }
}
