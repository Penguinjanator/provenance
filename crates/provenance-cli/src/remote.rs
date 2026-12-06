//! `provenance pull`: copy the graph of a hosted project into a repository.
//!
//! The pull reads `GET <project>/state` with the project key as a bearer
//! token. The answer is the state wire document with its revision as the
//! `ETag`, or `304` when the copy is at that revision. The key comes from
//! the environment only; no text that the pull writes or prints holds it.

use crate::registry_cli::BoundContext;
use camino::Utf8PathBuf;
use provenance_macros::rule;
use provenance_porcelain::pull::{PullInput, PullOutput};
use provenance_transport::repository::remote_copy::{install, PulledState, RemoteCopy};
use std::io::Read as _;
use std::time::Duration;

/// The environment variable that holds the project key.
const KEY_VARIABLE: &str = "PROVENANCE_KEY";

/// How long one read of the project state can take.
const TIMEOUT: Duration = Duration::from_secs(120);

/// The largest answer that a pull reads, in MiB: far above the state of a
/// large project.
const ANSWER_MIB: u64 = 64;

/// Pulls the state of the project of `input` into the repository of
/// `context`, and puts the project key only in the `Authorization` header of
/// the request: the output, the error texts and the files of the pull do not
/// hold it. The request goes only to an address that `project_address`
/// takes and follows no redirect, so the key goes to that address only.
#[rule("rule_pull_holds_no_key")]
#[rule("rule_pull_key_only_to_secure_address")]
pub fn pull(input: &PullInput, context: &BoundContext) -> anyhow::Result<PullOutput> {
    let project = project_address(&input.project)?;
    let key = project_key()?;
    let root = Utf8PathBuf::from(&context.repo);
    // The revision of the files, not of the marker, so that a pull repairs
    // a copy whose files changed.
    let current = match RemoteCopy::read(&root)? {
        Some(copy) if copy.project() == project && copy.revision().is_some() => {
            Some(RemoteCopy::files_revision(&root)?)
        }
        _ => None,
    };
    let mut request = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout(TIMEOUT)
        .build()
        .get(&format!("{project}/state"))
        .set("Authorization", &format!("Bearer {key}"));
    if let Some(revision) = &current {
        request = request.set("If-None-Match", &format!("\"{revision}\""));
    }
    let response = match request.call() {
        Ok(response) => response,
        Err(ureq::Error::Status(status, response)) => {
            return Err(refused(&project, status, response));
        }
        Err(ureq::Error::Transport(error)) => {
            anyhow::bail!(
                "could not reach the hosted project {project}: {error}. The copy is unchanged."
            )
        }
    };
    match (response.status(), current) {
        (304, Some(revision)) => Ok(PullOutput {
            project,
            revision,
            changed: false,
            written: 0,
            removed: 0,
        }),
        (200, _) => {
            let state = checked_state(&project, response)?;
            let revision = state.revision().to_owned();
            let installed = install(&root, &project, &state)?;
            Ok(PullOutput {
                project,
                revision,
                changed: installed.written + installed.removed > 0,
                written: installed.written,
                removed: installed.removed,
            })
        }
        (status, _) => anyhow::bail!(
            "the hosted project {project} answered the state read with status {status}. The copy \
             is unchanged."
        ),
    }
}

/// The state of an answer, refused before a write when the answer is
/// larger than the limit or its revision is not the digest of its entries.
#[rule("rule_pull_refuses_bad_answer")]
fn checked_state(project: &str, response: ureq::Response) -> anyhow::Result<PulledState> {
    let limit = ANSWER_MIB * 1024 * 1024;
    let mut body = Vec::new();
    response
        .into_reader()
        .take(limit + 1)
        .read_to_end(&mut body)?;
    if u64::try_from(body.len()).unwrap_or(u64::MAX) > limit {
        anyhow::bail!(
            "the answer of the hosted project {project} is larger than {ANSWER_MIB} MiB. The \
             copy is unchanged."
        );
    }
    PulledState::from_wire(&body)
}

/// The project address that a pull sends the key to: an `https` address, or
/// an `http` address only for a loopback host, so that the key does not
/// cross a network in clear text. An address with a user, a password, a
/// query or a fragment is refused.
#[rule("rule_pull_refuses_address_with_extra_parts")]
fn project_address(project: &str) -> anyhow::Result<String> {
    let address = project.trim_end_matches('/');
    let parsed = url::Url::parse(address)
        .map_err(|error| anyhow::anyhow!("the project address is not a URL: {error}"))?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        anyhow::bail!(
            "the project address names a user or a password; give the address without them, and \
             the project key in {KEY_VARIABLE}"
        );
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        anyhow::bail!(
            "the project address {address} has a query or a fragment; give the project address \
             only, such as https://<host>/projects/<project>"
        );
    }
    let loopback = match parsed.host() {
        Some(url::Host::Domain(domain)) => domain.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    };
    let taken = match parsed.scheme() {
        "https" => true,
        "http" => loopback,
        _ => false,
    };
    if !taken || parsed.cannot_be_a_base() {
        anyhow::bail!(
            "the project address {address} is not an https address; an http address is taken \
             only for a loopback host, because http sends the project key in clear text"
        );
    }
    // The address as the URL parser writes it, without a final `/`: a scheme
    // or a host in upper case names the same project as in lower case.
    Ok(parsed.as_str().trim_end_matches('/').to_owned())
}

/// The project key from the environment. A key that a header cannot carry
/// is refused, and the refusal does not give it.
fn project_key() -> anyhow::Result<String> {
    let key = std::env::var(KEY_VARIABLE).unwrap_or_default();
    let key = key.trim();
    if key.is_empty() {
        anyhow::bail!(
            "set {KEY_VARIABLE} to a project key of the hosted project; an editor of the project \
             makes one on its page"
        );
    }
    if !key.bytes().all(|byte| byte.is_ascii_graphic()) {
        anyhow::bail!("{KEY_VARIABLE} holds a character that is not in a project key");
    }
    Ok(key.to_owned())
}

/// The error of a refused read. The text gives the status and the error
/// kind of the answer, and never the key or the body.
fn refused(project: &str, status: u16, response: ureq::Response) -> anyhow::Error {
    let kind = response
        .into_string()
        .ok()
        .and_then(|body| serde_json::from_str::<serde_json::Value>(&body).ok())
        .and_then(|body| body["error"]["kind"].as_str().map(str::to_owned))
        .filter(|kind| {
            kind.bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte == b'_')
        })
        .map_or_else(String::new, |kind| format!(" {kind}"));
    let reason = match status {
        401 => format!(
            "refused the project key in {KEY_VARIABLE}: the key is wrong, revoked or of another \
             project"
        ),
        404 => "is not found, or it holds no graph".to_owned(),
        403 => "refused the request".to_owned(),
        _ => "did not answer the state read".to_owned(),
    };
    anyhow::anyhow!(
        "the hosted project {project} {reason} ({status}{kind}). The copy is unchanged."
    )
}
