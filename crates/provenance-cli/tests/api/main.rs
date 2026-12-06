//! The api tests of provenance-cli, compiled as one test binary.
//!
//! Each module is a test file in `tests/`. Each test binary links the full
//! dependency tree, so a small number of binaries keeps the coverage build
//! small. A support module that more than one file uses is declared here
//! once, and those files import it.

#[path = "../support"]
mod support {
    pub mod copy_targets;
    #[allow(dead_code)]
    pub mod hosted_project;
    pub mod record_review;
    pub mod review_paths;
}
#[path = "../support/bounded_process.rs"]
mod bounded_process;
#[path = "../cli_api_catalog_bounds.rs"]
mod cli_api_catalog_bounds;
#[path = "../cli_api_changed_state.rs"]
mod cli_api_changed_state;
#[path = "../cli_catalog.rs"]
mod cli_catalog;
#[path = "../cli_catalog_structured_input.rs"]
mod cli_catalog_structured_input;
#[path = "../cli_catch_up_characterization.rs"]
mod cli_catch_up_characterization;
#[path = "../cli_document_catch_up_cause.rs"]
mod cli_document_catch_up_cause;
#[path = "../cli_get_damaged_state.rs"]
mod cli_get_damaged_state;
#[path = "../cli_get_edit_etag.rs"]
mod cli_get_edit_etag;
#[path = "../cli_get_review_row_fault.rs"]
mod cli_get_review_row_fault;
#[path = "../cli_get_trace.rs"]
mod cli_get_trace;
#[path = "../cli_linked_state_entry.rs"]
mod cli_linked_state_entry;
#[path = "../cli_mcp_api_catalog.rs"]
mod cli_mcp_api_catalog;
#[path = "../cli_mcp_optional_actor.rs"]
mod cli_mcp_optional_actor;
#[path = "../cli_mcp_read_parity.rs"]
mod cli_mcp_read_parity;
#[path = "../cli_mcp_record_actions.rs"]
mod cli_mcp_record_actions;
#[path = "../cli_mcp_server.rs"]
mod cli_mcp_server;
#[path = "../cli_mcp_shared_commands.rs"]
mod cli_mcp_shared_commands;
#[path = "../cli_mcp_write_actor.rs"]
mod cli_mcp_write_actor;
#[path = "../cli_mcp_write_actor_parity.rs"]
mod cli_mcp_write_actor_parity;
#[path = "../cli_message_actor.rs"]
mod cli_message_actor;
#[path = "../cli_message_row_actor.rs"]
mod cli_message_row_actor;
#[path = "../cli_remote_copy_mcp.rs"]
mod cli_remote_copy_mcp;
#[path = "../cli_state_shard_repeated_field.rs"]
mod cli_state_shard_repeated_field;
#[path = "../porcelain_api.rs"]
mod porcelain_api;
#[path = "../porcelain_authoring.rs"]
mod porcelain_authoring;
#[path = "../porcelain_authoring_support/mod.rs"]
mod porcelain_authoring_support;
#[path = "../porcelain_bindings.rs"]
mod porcelain_bindings;
#[path = "../porcelain_discussion.rs"]
mod porcelain_discussion;
#[path = "../porcelain_dispatch.rs"]
mod porcelain_dispatch;
#[path = "../porcelain_search.rs"]
mod porcelain_search;
#[path = "../porcelain_target_routing.rs"]
mod porcelain_target_routing;
#[path = "../support/review_row_findings.rs"]
mod review_row_findings;
#[path = "../search_lifecycle.rs"]
mod search_lifecycle;
#[path = "../support/search_repository.rs"]
mod search_repository;
#[path = "../search_text_first_page.rs"]
mod search_text_first_page;
#[path = "../search_text_pages.rs"]
mod search_text_pages;
#[path = "../../../provenance-transport/tests/support/state_lines.rs"]
mod state_lines;
