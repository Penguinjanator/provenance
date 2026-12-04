//! The operation sequences that every layer of the simulation runs.
//!
//! Hegel draws a [`Case`]: the number of engines and a list of [`Step`]s.
//! The engine shrinks the choice sequence, so a step needs no shrinker of its
//! own. [`apply`] runs an operation on the store; [`Call`] is the same
//! operation as a call of the public contract.

mod apply;
mod call;

pub use apply::apply;
pub use call::Call;

use hegel::generators as gs;
use hegel::{DefaultGenerator, TestCase};
use provenance_core::TopicStatus;
use serde::Serialize;

/// The most steps that one case has.
pub const MAX_STEPS: usize = 40;

/// One step of a case.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, DefaultGenerator)]
pub enum Step {
    /// Gives `op` to an engine. A busy engine takes a turn instead.
    Write { engine: u8, op: Operation },
    /// Gives `op` to an engine, gives the engine turns until it waits to
    /// publish, then lands `outside` outside every engine. So the engine
    /// publishes on a moved base. The CLI layer reads the etag of an update,
    /// merges the outside write, and sends the update with that etag; when
    /// the outside write has no public route, it sends an update on the
    /// current etag. It runs another write after the outside write.
    WriteOnMovedBase {
        engine: u8,
        op: Operation,
        outside: Operation,
    },
    /// Lets one engine make its next storage call.
    Turn(u8),
    /// A fault of the storage or of an engine.
    Fault(Fault),
    /// Changes the state outside every engine, as a merge in git does.
    OutsideWrite(Operation),
}

impl Step {
    /// The steps that this step stands for when a layer cannot stop a
    /// write before its publish: a write on a moved base is an outside
    /// write and then the write.
    pub fn expand(&self) -> Vec<Self> {
        match self {
            Self::WriteOnMovedBase {
                engine,
                op,
                outside,
            } => vec![
                Self::OutsideWrite(outside.clone()),
                Self::Write {
                    engine: *engine,
                    op: op.clone(),
                },
            ],
            other => vec![other.clone()],
        }
    }
}

/// A fault that the simulated storage or an engine meets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, DefaultGenerator)]
pub enum Fault {
    /// The next publish is refused and lands no key.
    Refuse,
    /// The next publish lands `landed` keys and its outcome is unknown.
    UnknownOutcome { landed: u8 },
    /// The engine stops where it is; a new engine takes its place. The CLI
    /// layer kills the write process at a point of its publish. For a write
    /// of two keys or more: an even `at` when its transaction appears, an
    /// odd `at` when the publication marker appears while its transaction
    /// exists. For a write of one key, at each `at`: when its temporary file
    /// appears in the cache. The test reads after the kill whether the stop
    /// landed before or after the rename, or the write answered first.
    Stop { engine: u8, at: u8 },
}

/// A write operation of the engine. Small numbers pick a record, so that
/// operations of one case meet on the same records.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, DefaultGenerator)]
pub enum Operation {
    CreateRequirement {
        n: u8,
    },
    /// With `stale`, the update gives the etag the record had at the start.
    UpdateRequirement {
        n: u8,
        stale: bool,
    },
    PostMessage,
    SubmitReview,
    WithdrawReview {
        n: u8,
    },
    /// Rejects a review submission that an earlier operation made. The
    /// decision lands in a stage.
    DecideReview {
        n: u8,
    },
    /// Starts a Discussion on the first Requirement, or replies to one that
    /// an earlier operation started, on the version that it last knew.
    WriteDiscussion {
        reply: bool,
    },
    /// Archives a Requirement. The archive of its dependents lands in a
    /// stage.
    ///
    /// The archive is a status request. The allowed reviewer accepts it,
    /// unless `leave_open`: then the request stays open, so a later
    /// withdrawal or rejection can take it.
    ArchiveRequirement {
        n: u8,
        leave_open: bool,
    },
    ClaimTopic,
    ReleaseTopic,
    /// Two verification binding writes in one section.
    BindTwice {
        first: u8,
        second: u8,
    },
}

impl Operation {
    /// Tells if the operation always lands a stage when it succeeds. Other
    /// review writes stage too, and an archive stages when it archives a
    /// Requirement that was not archived.
    pub const fn always_stages(&self) -> bool {
        matches!(self, Self::DecideReview { .. })
    }
}

/// One drawn case.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Case {
    pub engines: u8,
    pub steps: Vec<Step>,
}

impl Case {
    /// Draws a case with two or three engines.
    pub fn draw(tc: &TestCase) -> Self {
        let engines = tc.draw(gs::integers::<u8>().min_value(2).max_value(3));
        let steps = tc.draw(gs::vecs(gs::default::<Step>()).max_size(MAX_STEPS));
        Self { engines, steps }
    }

    /// The steps of the case for the CLI layer, with each step expanded.
    pub fn expanded(&self) -> Vec<Step> {
        self.steps.iter().flat_map(Step::expand).collect()
    }
}

/// The scope of every simulated record.
pub const SCOPE: &str = "default";
/// The Requirement in the initial state.
pub const FIRST_REQUIREMENT: &str = "req_expiry";
/// The Requirement in the initial state that refines the first one, so an
/// archive of the first one archives it too.
pub const DETAIL_REQUIREMENT: &str = "req_expiry_detail";
/// The Rule in the initial state.
pub const FIRST_RULE: &str = "rule_expiry";
/// The Topic in the initial state.
pub const TOPIC: &str = "topic_owner";
/// The actor that the manifest lets decide a review.
pub const DECIDER: &str = "reviewer-lead";
/// The commit that an archive names.
pub const ARCHIVE_COMMIT: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

/// The Requirement that `n` picks: the first one or one of three new ones.
pub fn requirement_id(n: u8) -> String {
    match n % 4 {
        0 => FIRST_REQUIREMENT.to_owned(),
        other => format!("req_sim_{other}"),
    }
}

/// The Requirement that a create with `n` makes.
pub fn created_requirement_id(n: u8) -> String {
    format!("req_sim_{}", n % 3 + 1)
}

/// The file of a verification binding.
pub fn binding_file(n: u8) -> String {
    format!("tests/sim_{}.test.ts", n % 4)
}

/// A record that the laws follow.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Target {
    /// A Requirement and its description.
    Requirement(String),
    /// The status and the claim of the Topic.
    Topic,
}

/// The value of a record that the laws follow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    /// The record does not exist.
    Absent,
    /// The Requirement exists and has this description.
    Requirement { description: Option<String> },
    /// The status of the Topic and the actor that holds its claim.
    Topic {
        status: TopicStatus,
        claim: Option<String>,
    },
}

/// What an operation that succeeded did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum Effect {
    /// The operation had nothing to act on.
    Skipped,
    Created {
        id: String,
    },
    Described {
        id: String,
        description: String,
        etag: String,
    },
    Message {
        id: String,
    },
    Proposal {
        id: String,
    },
    Withdrawn {
        proposal: String,
    },
    Decided {
        proposal: String,
    },
    Discussion {
        id: String,
        version: u64,
    },
    Archived {
        id: String,
    },
    Claim {
        holder: Option<String>,
    },
    Bound {
        first: bool,
        second: bool,
    },
}

/// One operation with the values that the case resolved for it.
#[derive(Debug, Clone)]
pub struct Task {
    pub operation: u64,
    /// The engine slot; outside writes have none.
    pub engine: Option<usize>,
    pub op: Operation,
    /// The etag that a stale update gives.
    pub stale_etag: String,
    /// The proposal that a withdrawal or a decision names.
    pub proposal: Option<String>,
    /// The Discussion and the version that a reply names.
    pub discussion: Option<(String, u64)>,
}

impl Operation {
    /// The records that the operation writes when it lands, each with its value.
    ///
    /// The value comes from the operation, the engine that runs it and its
    /// number, so it is known also when the answer is not.
    ///
    /// - A create makes the Requirement with no description, and an update
    ///   gives it the description of the operation.
    /// - A claim holds the claim of its actor. The product refuses a claim
    ///   of a Topic that is not open, and no operation of the simulation
    ///   gives the Topic a status other than open or archived, so a claim
    ///   that lands shows an open Topic.
    /// - A release clears the claim. The product refuses a release unless
    ///   the actor holds the claim, and an archive clears the claim, so a
    ///   release that lands shows an open Topic.
    /// - An archive of the first Requirement archives its Topic and clears
    ///   the claim.
    pub fn writes(&self, engine: Option<usize>, operation: u64) -> Vec<(Target, Value)> {
        let topic = |status, claim| Value::Topic { status, claim };
        let write = match self {
            Self::CreateRequirement { n } => (
                Target::Requirement(created_requirement_id(*n)),
                Value::Requirement { description: None },
            ),
            Self::UpdateRequirement { n, .. } => (
                Target::Requirement(requirement_id(*n)),
                Value::Requirement {
                    description: Some(description(operation)),
                },
            ),
            Self::ClaimTopic => (Target::Topic, topic(TopicStatus::Open, Some(actor(engine)))),
            Self::ReleaseTopic => (Target::Topic, topic(TopicStatus::Open, None)),
            Self::ArchiveRequirement {
                n,
                leave_open: false,
            } if requirement_id(*n) == FIRST_REQUIREMENT => {
                (Target::Topic, topic(TopicStatus::Archived, None))
            }
            _ => return Vec::new(),
        };
        vec![write]
    }
}

/// The value of each record that the laws follow, in the initial state.
///
/// The first Requirement has no description, the Requirements that a create
/// makes do not exist, and the Topic is open with no claim.
pub fn initial_values() -> Vec<(Target, Value)> {
    let mut values = vec![
        (
            Target::Requirement(FIRST_REQUIREMENT.to_owned()),
            Value::Requirement { description: None },
        ),
        (
            Target::Topic,
            Value::Topic {
                status: TopicStatus::Open,
                claim: None,
            },
        ),
    ];
    for n in 0..3 {
        values.push((
            Target::Requirement(created_requirement_id(n)),
            Value::Absent,
        ));
    }
    values
}

/// The actor of a claim: each engine is its own agent.
fn actor(engine: Option<usize>) -> String {
    engine.map_or_else(|| "outside".to_owned(), |slot| format!("engine-{slot}"))
}

/// The description that update `operation` writes.
fn description(operation: u64) -> String {
    format!("Description from operation {operation}")
}

impl Task {
    /// The actor of a claim: each engine is its own agent.
    pub fn actor(&self) -> String {
        actor(self.engine)
    }

    /// The description that an update writes.
    pub fn description(&self) -> String {
        description(self.operation)
    }

    /// The body of a message or a Discussion entry.
    pub fn body(&self) -> String {
        format!("Message from operation {}", self.operation)
    }
}

/// What the case knows when it gives an operation out.
#[derive(Debug, Clone)]
pub struct Context {
    first_etag: String,
    proposals: Vec<String>,
    discussions: Vec<(String, u64)>,
}

impl Context {
    pub const fn new(first_etag: String) -> Self {
        Self {
            first_etag,
            proposals: Vec::new(),
            discussions: Vec::new(),
        }
    }

    /// Learns the proposals and the Discussions that earlier operations made.
    pub fn learn(&mut self, effects: impl IntoIterator<Item = Effect>) {
        for effect in effects {
            match effect {
                Effect::Proposal { id } if !self.proposals.contains(&id) => {
                    self.proposals.push(id);
                }
                Effect::Discussion { id, version } => {
                    match self.discussions.iter_mut().find(|(known, _)| *known == id) {
                        Some(known) => known.1 = known.1.max(version),
                        None => self.discussions.push((id, version)),
                    }
                }
                _ => {}
            }
        }
    }

    pub fn task(&self, operation: u64, engine: Option<usize>, op: Operation) -> Task {
        let pick = |n: u8, count: usize| usize::from(n) % count;
        let proposal = match &op {
            Operation::WithdrawReview { n } | Operation::DecideReview { n }
                if !self.proposals.is_empty() =>
            {
                Some(self.proposals[pick(*n, self.proposals.len())].clone())
            }
            _ => None,
        };
        let discussion = match &op {
            Operation::WriteDiscussion { reply: true } => self.discussions.last().cloned(),
            _ => None,
        };
        Task {
            operation,
            engine,
            op,
            stale_etag: self.first_etag.clone(),
            proposal,
            discussion,
        }
    }
}
