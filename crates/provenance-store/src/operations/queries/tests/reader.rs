//! The reader entry: every answer carries a stamp at the stored serial,
//! the handles put their words on it, and a canonical edit moves the
//! serial under catch-up.

mod adapter;
mod characterization;
mod freshness;
mod guard;
mod outputs;
#[cfg(unix)]
mod read_only;
mod refuse_stale;
mod rows_bound;
mod shared_catch_up;

use super::comparison::requests;
use super::comparison::test_stores::{self, TestStore};
use crate::cache::open_cache;
use crate::operations::queries::{self, records};
use crate::operations::read_policy::ReadPolicy;
use crate::operations::reader::{answer, ReadSnapshot};
use crate::operations::stamp::{seal, READ_DERIVATION};
use provenance_core::protocol::{
    GetQuery, GetResult, ImpactQuery, ResolveSymbolQuery, StaleQuery, Stamp, StampPolicy, Stamped,
    SDK_PROTOCOL_VERSION,
};
use provenance_core::{NodeType, Requirement, Rule};
use provenance_macros::verifies;

async fn incompatible_delete_mode_cache(store: &TestStore) -> Vec<u8> {
    use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode};
    use sqlx::{Connection, SqliteConnection};

    crate::cache::catch_up_state(&store.repository())
        .await
        .unwrap();
    let options = SqliteConnectOptions::new()
        .filename(store.layout().cache_db_path())
        .journal_mode(SqliteJournalMode::Delete);
    let mut connection = SqliteConnection::connect_with(&options).await.unwrap();
    sqlx::query("UPDATE projection_validation SET version = 0")
        .execute(&mut connection)
        .await
        .unwrap();
    connection.close().await.unwrap();
    std::fs::read(store.layout().cache_db_path()).unwrap()
}

/// The latest revision serial and the instance id, read directly.
async fn stored(store: &TestStore) -> (i64, String) {
    let pool = open_cache(&store.layout()).await.unwrap();
    let serial: i64 = sqlx::query_scalar("SELECT MAX(serial) FROM projection_revision")
        .fetch_one(pool.pool())
        .await
        .unwrap();
    let instance_id: String = sqlx::query_scalar("SELECT instance_id FROM projection_instance")
        .fetch_one(pool.pool())
        .await
        .unwrap();
    pool.close().await.unwrap();
    (serial, instance_id)
}

/// Changes the statement of each Requirement in the files, past the
/// writers, as a pull does: the projection no longer agrees with the files,
/// so the next catch-up read has a pass to run.
#[cfg(unix)]
pub(super) fn make_projection_stale(store: &test_stores::TestStore) {
    let requirements = store
        .layout()
        .scopes_dir()
        .join(store.scope.as_str())
        .join("requirements");
    for entry in std::fs::read_dir(&requirements).unwrap() {
        let path = camino::Utf8PathBuf::from_path_buf(entry.unwrap().path()).unwrap();
        crate::cache::tests::fixtures::rewrite_records(&path, |record| {
            record["statement"] = "The statement changed in the files.".into();
        });
    }
}

pub(super) fn get_query(id: &str) -> GetQuery {
    GetQuery {
        protocol_version: Some(SDK_PROTOCOL_VERSION),
        node_type: NodeType::Requirement,
        id: id.into(),
    }
}

/// One `get` through the reader under the given policy.
pub(super) async fn get_through(
    store: &TestStore,
    policy: ReadPolicy,
) -> anyhow::Result<Stamped<GetResult>> {
    answer(&store.repository(), policy, move |ctx| {
        Box::pin(async move { records::get(ctx, get_query("req_overtime")).await })
    })
    .await
}

fn words(stamp: &Stamp) -> (Vec<&str>, Vec<&str>) {
    (
        stamp.attested.iter().map(String::as_str).collect(),
        stamp.live.iter().map(String::as_str).collect(),
    )
}

/// The stamps of the four graph operations over `req_overtime`.
async fn graph_stamps(store: &TestStore) -> Vec<(&'static str, Stamp)> {
    let repository = store.repository();
    vec![
        (
            "get",
            queries::get(
                &repository,
                ReadPolicy::default(),
                get_query("req_overtime"),
            )
            .await
            .unwrap()
            .stamp,
        ),
        (
            "search",
            queries::search(
                &repository,
                ReadPolicy::default(),
                requests::search("pay", Vec::new()),
            )
            .await
            .unwrap()
            .stamp,
        ),
        (
            "neighbors",
            queries::neighbors(
                &repository,
                ReadPolicy::default(),
                requests::neighbors("req_overtime", 10),
            )
            .await
            .unwrap()
            .stamp,
        ),
        (
            "trace",
            queries::trace(
                &repository,
                ReadPolicy::default(),
                requests::trace("req_overtime", 10),
            )
            .await
            .unwrap()
            .stamp,
        ),
    ]
}

/// The stamps of the four operations that read a live part beside
/// canonical state.
async fn evidence_stamps(store: &TestStore, base: &str) -> Vec<(&'static str, Stamp)> {
    let repository = store.repository();
    let version = Some(SDK_PROTOCOL_VERSION);
    vec![
        (
            "impact",
            queries::impact(
                &repository,
                ReadPolicy::default(),
                ImpactQuery {
                    protocol_version: version,
                    id: "req_overtime".into(),
                    node_type: None,

                    limit: 10,
                },
            )
            .await
            .unwrap()
            .stamp,
        ),
        (
            "evidence",
            queries::evidence(
                &repository,
                ReadPolicy::default(),
                requests::evidence("rule_overtime", Some(base.to_string())),
            )
            .await
            .unwrap()
            .stamp,
        ),
        (
            "stale",
            queries::stale(
                &repository,
                ReadPolicy::default(),
                StaleQuery {
                    protocol_version: version,
                    base: base.to_string(),
                    head: None,
                    rules: Vec::new(),

                    limit: 10,
                },
            )
            .await
            .unwrap()
            .stamp,
        ),
        (
            "resolve_symbol",
            queries::resolve_symbol(
                &repository,
                ReadPolicy::default(),
                ResolveSymbolQuery {
                    protocol_version: version,
                    file: "src/pay.rs".into(),
                    symbol: None,
                    line: None,
                    cursor: None,
                    limit: 10,
                },
            )
            .await
            .unwrap()
            .stamp,
        ),
    ]
}

#[tokio::test]
#[verifies("rule_query_answer_carries_a_stamp", examples)]
async fn every_answer_carries_a_stamp_at_the_stored_serial() {
    let store = test_stores::seeded_queries();
    let base = store.base_commit.clone().expect("a commit to diff against");
    let mut stamps = graph_stamps(&store).await;
    stamps.extend(evidence_stamps(&store, &base).await);
    assert_eq!(stamps.len(), 8);

    let (serial, instance_id) = stored(&store).await;
    for (operation, stamp) in &stamps {
        assert_eq!(stamp.serial, serial, "{operation} serial");
        assert_eq!(stamp.instance_id, instance_id, "{operation} instance");
        assert_eq!(stamp.derivation, READ_DERIVATION, "{operation} derivation");
        assert_eq!(stamp.policy, StampPolicy::CatchUp, "{operation} policy");
        assert!(stamp.digest.starts_with("sha256:"), "{operation} digest");
        let (attested, live): (&[&str], &[&str]) = match *operation {
            "get" => (&["requirements"], &[]),
            "neighbors" | "trace" => (&["relations", "requirements", "sources"], &[]),
            "search" => (
                &[
                    "questions",
                    "requirements",
                    "resolutions",
                    "rules",
                    "sources",
                    "topics",
                ],
                &[],
            ),
            "impact" => (
                &["relations", "requirements", "rules", "sources"],
                &["scanned_sites"],
            ),
            "resolve_symbol" => (
                &["implementation_bindings", "rules", "verification_bindings"],
                &["scanned_sites"],
            ),
            "evidence" => (
                &[
                    "implementation_bindings",
                    "requirement_reviews",
                    "verification_bindings",
                ],
                &["canonical", "diff", "scanned_sites", "verification_runs"],
            ),
            "stale" => (&[], &["canonical", "diff"]),
            _ => (&[], &["canonical"]),
        };
        assert_eq!(
            words(stamp),
            (attested.to_vec(), live.to_vec()),
            "{operation} stamp words"
        );
    }
}

#[tokio::test]
#[verifies("rule_stamp_lists_a_live_word_for_uncovered_parts", examples)]
async fn evidence_without_a_base_lists_no_diff() {
    let store = test_stores::seeded_queries();
    let answer = queries::evidence(
        &store.repository(),
        ReadPolicy::default(),
        requests::evidence("rule_overtime", None),
    )
    .await
    .unwrap();
    assert!(answer.result.stale.is_none());
    assert_eq!(
        words(&answer.stamp).1,
        ["scanned_sites", "verification_runs"],
        "canonical is read for the diff half alone, so it is not listed either"
    );
}

#[tokio::test]
#[verifies("rule_stamp_attests_every_table_read", examples)]
async fn a_table_handle_puts_its_word_in_attested() {
    let store = test_stores::seeded_queries();
    crate::cache::catch_up_state(&store.repository())
        .await
        .unwrap();
    let stamped = answer(&store.repository(), ReadPolicy::default(), |ctx| {
        Box::pin(async move {
            let requirements = ctx.snapshot().table::<Requirement>();
            let rows = requirements.count().await?;
            let relations = ctx.snapshot().relations().count().await?;
            Ok((rows, relations))
        })
    })
    .await
    .unwrap();
    assert_eq!(stamped.result, (1, 0), "one requirement; no relation rows");
    assert_eq!(
        words(&stamped.stamp),
        (vec!["relations", "requirements"], Vec::new())
    );

    let pool = open_cache(&store.layout()).await.unwrap();
    let snapshot = ReadSnapshot::open(
        crate::read_database::file::begin(pool.pool())
            .await
            .unwrap(),
        &store.scope,
    )
    .await
    .unwrap()
    .expect("a revision");
    let _rules = snapshot.table::<Rule>();
    let context = crate::operations::reader::ReadContext::for_test(snapshot, store.repository());
    let _store = context
        .live(crate::operations::reader::Live::Canonical)
        .store();
    let stamp = seal(context, StampPolicy::AnnotateOnly);
    assert_eq!(words(&stamp), (vec!["rules"], vec!["canonical"]));
    pool.close().await.unwrap();
}

#[tokio::test]
async fn a_canonical_edit_advances_the_serial_under_catch_up() {
    let store = test_stores::seeded_queries();
    let first = get_through(&store, ReadPolicy::default()).await.unwrap();
    crate::cache::tests::fixtures::create_requirement(
        &store.state_store(),
        &store.scope,
        "req_second",
        provenance_core::RequirementStatus::Active,
    );
    let second = get_through(&store, ReadPolicy::default()).await.unwrap();
    assert_eq!(second.stamp.serial, first.stamp.serial + 1);
    assert_ne!(second.stamp.digest, first.stamp.digest);
    assert_eq!(second.stamp.instance_id, first.stamp.instance_id);
    assert!(second.freshness_error.is_none());
}

/// `stale` resolves the commit range before it reads the store, so when
/// both are bad the range is the error.
#[tokio::test]
async fn a_bad_base_is_refused_before_the_store_is_read() {
    let store = test_stores::seeded_queries();
    // One healthy read materializes, so the later reads answer at the
    // stored serial and reach the operation.
    get_through(&store, ReadPolicy::default()).await.unwrap();
    let shard = crate::shards::requirements_path(&store.layout(), &store.scope);
    std::fs::write(&shard, "not a record\n").unwrap();
    let refused = queries::stale(
        &store.repository(),
        ReadPolicy::default(),
        StaleQuery {
            protocol_version: Some(SDK_PROTOCOL_VERSION),
            base: "no_such_commit".into(),
            head: None,
            rules: Vec::new(),

            limit: 10,
        },
    )
    .await
    .unwrap_err();
    let text = format!("{refused:#}");
    assert!(text.contains("rev-parse"), "{text}");
    let refused = queries::evidence(
        &store.repository(),
        ReadPolicy::default(),
        requests::evidence("rule_overtime", Some("no_such_commit".into())),
    )
    .await
    .unwrap_err();
    let text = format!("{refused:#}");
    assert!(text.contains("rev-parse"), "{text}");
}

#[cfg(unix)]
mod hash_races;
