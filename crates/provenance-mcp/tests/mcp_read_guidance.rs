//! The instructions of a served host teach an agent to read the graph before it changes
//! code, with the MCP tool names, before the record types and the actions.
#![cfg(feature = "test-fixture")]

use crate::mcp_instructions::served_tools;
use crate::support::{fixture_host, records::Repository};
use provenance_macros::verifies;

/// The read lines of a host that shows search, get and trace.
const READ_LINES: [&str; 3] = [
    "- Before you change a file, use search with its `file` and `symbol` to find the Rules \
     bound to it, and read each one with get. An active Rule is an obligation that your \
     change keeps. Change the Rule only when you intend to change the obligation.\n",
    "- When a test with a Verification binding (`#[verifies]`, `@provenance verification`) \
     fails, read its Rule with get before you change the test.\n",
    "- Before you decide that a Rule is wrong, use trace to find where it came from.\n",
];

#[tokio::test]
#[verifies("rule_guidance_teaches_bound_rule_reads", examples)]
#[verifies("rule_guidance_teaches_rule_read_on_test_failure", examples)]
#[verifies("rule_guidance_teaches_trace_before_rule_change", examples)]
#[verifies("rule_guidance_puts_reads_before_writes", examples)]
async fn a_served_host_teaches_reads_before_the_records_and_the_writes() {
    let repository = Repository::new("The shared graph is readable.");
    let (_, instructions) = served_tools(fixture_host::full(&repository)).await;
    for line in READ_LINES {
        assert_eq!(
            instructions.matches(line).count(),
            1,
            "{line}{instructions}"
        );
    }
    let at = |text: &str| instructions.find(text).unwrap_or_else(|| panic!("{text}"));
    let read = at("\n## Read before you change code\n");
    assert!(read < at(READ_LINES[0]), "{instructions}");
    assert!(at(READ_LINES[2]) < at("\n## Records\n"), "{instructions}");
    assert!(at("\n## Records\n") < at("\n- change: "), "{instructions}");
}
