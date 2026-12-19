//! The session start hooks that load the prime text into a new session of an agent
//! harness. A hook file of the project can hold settings and hooks of the user, so a plan
//! changes only the Provenance hook and keeps each other key in its order.

mod ordered_json;

use crate::atomic_file::{FileRollbackJournal, FileSnapshot};
use crate::onboarding::{Invocation, NATIVE_COMMAND};
use anyhow::Context;
use ordered_json::Value;
use provenance_macros::rule;
use provenance_porcelain::init::{InvocationChannel, PackageManager};
use std::path::{Path, PathBuf};

/// The session start events of the Provenance hook: a new session, and a session after a
/// clear or a compaction, which lose the prime text.
const MATCHER: &str = "startup|clear|compact";

/// An agent harness that runs a session start hook from a file of the project.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Harness {
    ClaudeCode,
    Codex,
}

impl Harness {
    /// Each harness, in the order of the hook files.
    pub const ALL: [Self; 2] = [Self::ClaudeCode, Self::Codex];

    /// The hook file of the harness, relative to the project, with `/` between the parts.
    pub const fn path(self) -> &'static str {
        match self {
            Self::ClaudeCode => ".claude/settings.json",
            Self::Codex => ".codex/hooks.json",
        }
    }

    /// What a person does after a change to the hook file, for the summary: Codex runs a
    /// changed project hook only after the person trusts it.
    pub const fn next_step(self) -> Option<&'static str> {
        match self {
            Self::ClaudeCode => None,
            Self::Codex => Some("trust it in Codex with /hooks"),
        }
    }
}

/// What a plan does to the Provenance hook of one file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HookStatus {
    Unchanged,
    Added,
    Updated,
}

/// One hook file: its state before the plan, the bytes after it, and the change.
pub struct HookFile {
    pub harness: Harness,
    before: FileSnapshot,
    after: Vec<u8>,
    pub status: HookStatus,
}

impl HookFile {
    /// Whether the file did not exist before the plan.
    pub fn is_new(&self) -> bool {
        self.before.bytes().is_none()
    }
}

/// The hook files of a project and what the plan does to each one.
pub struct HookPlan {
    base: PathBuf,
    pub files: Vec<HookFile>,
}

/// Plan the Provenance hook in each hook file of the project at `base`. The hook runs
/// `<command> prime`. With no `command`, the plan keeps the command of a Provenance hook in
/// the file, or else uses the native command.
///
/// A hook file whose root, `hooks` or `SessionStart` value has the wrong JSON type is
/// refused before any write.
#[rule("rule_init_installs_claude_session_hook")]
#[rule("rule_init_installs_codex_session_hook")]
#[rule("rule_hook_install_keeps_user_settings")]
#[rule("rule_hook_install_repeats_without_change")]
#[rule("rule_hook_install_refuses_unreadable_settings")]
pub fn plan_at(base: &Path, command: Option<&'static str>) -> anyhow::Result<HookPlan> {
    let files = Harness::ALL
        .into_iter()
        .map(|harness| plan_file(base, harness, command))
        .collect::<anyhow::Result<_>>()?;
    Ok(HookPlan {
        base: base.to_path_buf(),
        files,
    })
}

impl HookPlan {
    /// Refuses a hook file that changed after the plan.
    pub fn recheck(&self) -> anyhow::Result<()> {
        self.files
            .iter()
            .try_for_each(|file| file.before.recheck(&self.path_of(file)))
    }

    /// Writes each changed hook file in `journal`, so that a rollback restores it.
    pub fn apply_in(&self, journal: &mut FileRollbackJournal) -> anyhow::Result<()> {
        self.files
            .iter()
            .filter(|file| file.status != HookStatus::Unchanged)
            .try_for_each(|file| journal.replace(&self.path_of(file), &file.before, &file.after))
    }

    /// Whether the plan changes no file.
    pub fn is_unchanged(&self) -> bool {
        self.files
            .iter()
            .all(|file| file.status == HookStatus::Unchanged)
    }

    fn path_of(&self, file: &HookFile) -> PathBuf {
        file.harness
            .path()
            .split('/')
            .fold(self.base.clone(), |path, part| path.join(part))
    }
}

fn plan_file(
    base: &Path,
    harness: Harness,
    command: Option<&'static str>,
) -> anyhow::Result<HookFile> {
    let relative = harness.path();
    let path = relative
        .split('/')
        .fold(base.to_path_buf(), |path, part| path.join(part));
    let before = FileSnapshot::read(&path)?;
    let mut root = match before.bytes() {
        None => Value::Object(Vec::new()),
        Some(bytes) => serde_json::from_slice(bytes)
            .with_context(|| format!("{relative} is not valid JSON; correct it and retry"))?,
    };
    let wrong_type = |name: &str, kind: &str| {
        anyhow::anyhow!("the {name} value of {relative} is not a JSON {kind}; correct it and retry")
    };
    let hooks = root
        .member_or("hooks", Value::Object(Vec::new()))
        .ok_or_else(|| wrong_type("root", "object"))?;
    let groups = match hooks.member_or("SessionStart", Value::Array(Vec::new())) {
        Some(Value::Array(groups)) => groups,
        Some(_) => return Err(wrong_type("hooks.SessionStart", "array")),
        None => return Err(wrong_type("hooks", "object")),
    };
    let found = groups.iter().find_map(provenance_command);
    let command = command.or(found).unwrap_or(NATIVE_COMMAND);
    let desired = hook_group(command);
    let status = merge(groups, desired);
    let after = match status {
        HookStatus::Unchanged => before.bytes().map_or_else(Vec::new, <[u8]>::to_vec),
        HookStatus::Added | HookStatus::Updated => root.to_pretty(),
    };
    Ok(HookFile {
        harness,
        before,
        after,
        status,
    })
}

/// Puts `desired` in `groups` in place of each Provenance hook. A group that has only
/// Provenance hooks goes. The desired group goes before the first group that had a
/// Provenance hook, or at the end.
fn merge(groups: &mut Vec<Value>, desired: Value) -> HookStatus {
    let ours: Vec<usize> = groups
        .iter()
        .enumerate()
        .filter(|(_, group)| provenance_command(group).is_some())
        .map(|(at, _)| at)
        .collect();
    if let [only] = ours.as_slice() {
        if same(&groups[*only], &desired) {
            return HookStatus::Unchanged;
        }
    }
    let Some(&first) = ours.first() else {
        groups.push(desired);
        return HookStatus::Added;
    };
    let mut position = 0;
    let mut kept = Vec::with_capacity(groups.len());
    for (at, mut group) in groups.drain(..).enumerate() {
        if at == first {
            position = kept.len();
        }
        if ours.contains(&at) {
            if let Some(Value::Array(hooks)) = group.member_or("hooks", Value::Null) {
                hooks.retain(|hook| command_of(hook).is_none());
                if hooks.is_empty() {
                    continue;
                }
            }
        }
        kept.push(group);
    }
    kept.insert(position, desired);
    *groups = kept;
    HookStatus::Updated
}

/// Whether two values are the same JSON value. The order of the members of an object does
/// not count, so a user who orders the keys of the Provenance hook in another way gets no
/// change.
fn same(left: &Value, right: &Value) -> bool {
    serde_json::to_value(left).ok() == serde_json::to_value(right).ok()
}

/// The group of the Provenance hook that runs `<command> prime`.
fn hook_group(command: &str) -> Value {
    let text = |value: &str| Value::String(value.to_owned());
    Value::Object(vec![
        ("matcher".to_owned(), text(MATCHER)),
        (
            "hooks".to_owned(),
            Value::Array(vec![Value::Object(vec![
                ("type".to_owned(), text("command")),
                ("command".to_owned(), text(&format!("{command} prime"))),
            ])]),
        ),
    ])
}

/// The Provenance command of the first Provenance hook of a group.
fn provenance_command(group: &Value) -> Option<&'static str> {
    let Some(Value::Array(hooks)) = group.get("hooks") else {
        return None;
    };
    hooks.iter().find_map(command_of)
}

/// The Provenance command of a hook that runs `<command> prime` for a command that init
/// can select.
fn command_of(hook: &Value) -> Option<&'static str> {
    let Some(Value::String(text)) = hook.get("command") else {
        return None;
    };
    known_commands().find(|command| text.strip_suffix(" prime") == Some(*command))
}

/// Each command that init can select to run Provenance.
fn known_commands() -> impl Iterator<Item = &'static str> {
    let managers = [
        PackageManager::Npm,
        PackageManager::Pnpm,
        PackageManager::Yarn,
        PackageManager::Bun,
        PackageManager::Deno,
        PackageManager::Nub,
    ];
    std::iter::once((InvocationChannel::Native, None))
        .chain(managers.map(|manager| (InvocationChannel::Typescript, Some(manager))))
        .filter_map(|(channel, manager)| Invocation::from_cli(channel, manager).ok())
        .map(|invocation| invocation.command())
}

#[cfg(test)]
mod tests;
