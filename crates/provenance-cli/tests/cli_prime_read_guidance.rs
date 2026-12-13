//! Prime teaches an agent to read the graph before it changes code, with the CLI command
//! names, before the record types and the writes, and the text fits in the session start
//! context of an agent harness.

use assert_cmd::Command;
use provenance_macros::verifies;

/// The largest prime text, in characters, that an agent harness puts into the context of a
/// new session in full. Claude Code and Codex keep up to 10,000 characters of a session
/// start hook; this limit leaves space for a hook of the project.
const SESSION_CONTEXT_LIMIT: usize = 8_000;

/// The read lines of the CLI, which shows search, get and trace.
const READ_LINES: [&str; 3] = [
    "- Before you change a file, use search with its `file` and `symbol` to find the Rules \
     bound to it, and read each one with get. An active Rule is an obligation that your \
     change keeps. Change the Rule only when you intend to change the obligation.\n",
    "- When a test with a Verification binding (`#[verifies]`, `@provenance verification`) \
     fails, read its Rule with get before you change the test.\n",
    "- Before you decide that a Rule is wrong, use trace to find where it came from.\n",
];

/// The stdout of `provenance prime` in an empty directory.
fn prime() -> String {
    let repo = tempfile::tempdir().unwrap();
    let output = Command::cargo_bin("provenance")
        .unwrap()
        .current_dir(repo.path())
        .arg("prime")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    String::from_utf8(output).unwrap()
}

#[test]
#[verifies("rule_guidance_teaches_bound_rule_reads", examples)]
#[verifies("rule_guidance_teaches_rule_read_on_test_failure", examples)]
#[verifies("rule_guidance_teaches_trace_before_rule_change", examples)]
#[verifies("rule_guidance_puts_reads_before_writes", examples)]
fn prime_teaches_reads_before_the_records_and_the_writes() {
    let text = prime();
    for line in READ_LINES {
        assert_eq!(text.matches(line).count(), 1, "{line}{text}");
    }
    let at = |part: &str| text.find(part).unwrap_or_else(|| panic!("{part}\n{text}"));
    assert!(
        at("\n## Read before you change code\n") < at(READ_LINES[0]),
        "{text}"
    );
    assert!(at(READ_LINES[2]) < at("\n## Records\n"), "{text}");
    let first_write = text
        .lines()
        .position(|line| line.starts_with("- <id> "))
        .map(|line| {
            text.lines()
                .take(line)
                .map(|line| line.len() + 1)
                .sum::<usize>()
        })
        .unwrap_or_else(|| panic!("prime gives no write line:\n{text}"));
    assert!(at("\n## Records\n") < first_write, "{text}");
}

#[test]
#[verifies("rule_prime_fits_session_context", examples)]
fn prime_fits_the_session_start_context() {
    let text = prime();
    let characters = text.chars().count();
    assert!(
        characters < SESSION_CONTEXT_LIMIT,
        "prime has {characters} characters:\n{text}"
    );
}
