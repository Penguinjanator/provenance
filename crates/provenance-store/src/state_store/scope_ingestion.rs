use super::read_budget::ensure_slice_within_read_budget;
use super::{
    ensure_new_ids_assignable, read_jsonl_held, read_message_shards_held, serde_name, Access,
    StateStore,
};
use crate::families::ProjectionFamily;
use provenance_core::{NodeType, ScopeId, Thread, ThreadStatus};
use provenance_macros::rule;

macro_rules! collect_node_ids {
    ($records:ident, $kinds:ident, $shards:ident, $field:ident, [$node:ident]) => {
        $kinds.push(NodeType::$node);
        $records.extend(
            $shards
                .$field
                .iter()
                .map(|record| (NodeType::$node, &record.id)),
        );
    };
    ($records:ident, $kinds:ident, $shards:ident, $field:ident, []) => {};
}

macro_rules! ensure_assignable {
    (
        $store:ident, $scope:ident, $shards:ident, $field:ident,
        $path:ident, $strategy:ident, node_budget
    ) => {};
    (
        $store:ident, $scope:ident, $shards:ident, $field:ident,
        $path:ident, $strategy:ident, assignable
    ) => {
        ensure_new_ids_assignable(
            &read_jsonl_held($store, &crate::shards::$path(&$store.layout, $scope))?,
            $shards.$field,
            |record| record.id.as_str(),
        )?;
    };
    (
        $store:ident, $scope:ident, $shards:ident, $field:ident,
        $path:ident, $strategy:ident, assignable_budget
    ) => {
        ensure_assignable!($store, $scope, $shards, $field, $path, $strategy, assignable);
    };
    (
        $store:ident, $scope:ident, $shards:ident, $field:ident,
        $path:ident, direct, threads_assignable_budget
    ) => {
        ensure_assignable!($store, $scope, $shards, $field, $path, direct, assignable);
    };
    (
        $store:ident, $scope:ident, $shards:ident, $field:ident,
        $path:ident, messages, messages_assignable_budget
    ) => {
        ensure_new_ids_assignable(
            &read_message_shards_held($store, $scope)?,
            $shards.$field,
            |record| record.id.as_str(),
        )?;
    };
}

macro_rules! write_binding {
    (
        verification, $store:ident, $scope:ident, $shards:ident, $written:ident,
        $variant:ident, $field:ident,
        verification
    ) => {
        write_family!($store, $scope, $shards, $written, $variant, $field);
    };
    (
        implementation, $store:ident, $scope:ident, $shards:ident, $written:ident,
        $variant:ident, $field:ident,
        implementation
    ) => {
        write_family!($store, $scope, $shards, $written, $variant, $field);
    };
    (
        verification, $store:ident, $scope:ident, $shards:ident, $written:ident,
        $variant:ident, $field:ident,
        implementation
    ) => {};
    (
        implementation, $store:ident, $scope:ident, $shards:ident, $written:ident,
        $variant:ident, $field:ident,
        verification
    ) => {};
}

macro_rules! ensure_binding_assignable {
    (
        $store:ident, $scope:ident, $shards:ident, verification,
        verification,
        $field:ident, $path:ident, $strategy:ident, $import:ident
    ) => {
        ensure_assignable!($store, $scope, $shards, $field, $path, $strategy, $import);
    };
    (
        $store:ident, $scope:ident, $shards:ident, implementation,
        implementation,
        $field:ident, $path:ident, $strategy:ident, $import:ident
    ) => {
        ensure_assignable!($store, $scope, $shards, $field, $path, $strategy, $import);
    };
    (
        $store:ident, $scope:ident, $shards:ident, $phase:ident,
        $other:ident,
        $field:ident, $path:ident, $strategy:ident, $import:ident
    ) => {};
}

/// Writes the shard of one family and adds its records to the count `$written`.
macro_rules! write_family {
    (
        $store:ident, $scope:ident, $shards:ident, $written:ident,
        $variant:ident, $field:ident
    ) => {
        $store.put_jsonl_records(
            &ProjectionFamily::$variant.shard_path(&$store.layout, $scope),
            $shards.$field,
        )?;
        $written += $shards.$field.len();
        crate::test_probes::at(concat!("scope_import_", stringify!($field), "_written"))?;
    };
}

macro_rules! define_imported_scope_shards {
    (
        export { $(
            $export_variant:ident {
                record: $export_type:ty,
                field: $export_field:ident,
                path: $export_path:ident,
                meta: $export_meta:tt,
                node: [$($export_node:tt)*],
                reader: {
                    open: $export_reader:ident,
                    strategy: $export_strategy:ident
                },
                id: $export_id:ident,
                loader: [$($export_loader:tt)*],
                graph: [$($export_graph:tt)*],
                import: [$export_import:ident],
                catalog: [$($export_catalog:tt)*],
                route: [$($export_route:tt)*]
                $(, review: $export_review:ident)?
            };
        )* }
        canonical { $(
            $canonical_variant:ident {
                record: $canonical_type:ty,
                field: $canonical_field:ident,
                path: $canonical_path:ident,
                meta: $canonical_meta:tt,
                node: [$($canonical_node:tt)*],
                reader: {
                    open: $canonical_reader:ident,
                    strategy: $canonical_strategy:ident
                },
                id: $canonical_id:ident,
                loader: [$($canonical_loader:tt)*],
                graph: [$($canonical_graph:tt)*],
                import: [$canonical_import:ident],
                catalog: [$($canonical_catalog:tt)*],
                route: [$($canonical_route:tt)*]
                $(, review: $canonical_review:ident)?
            };
        )* }
        bindings { $(
            $binding_variant:ident {
                record: $binding_type:ty,
                field: $binding_field:ident,
                path: $binding_path:ident,
                meta: $binding_meta:tt,
                node: [$($binding_node:tt)*],
                reader: {
                    open: $binding_reader:ident,
                    strategy: $binding_strategy:ident
                },
                id: $binding_id:ident,
                loader: [$($binding_loader:tt)*],
                graph: [$($binding_graph:tt)+],
                import: [$binding_import:ident],
                catalog: [$($binding_catalog:tt)*],
                route: [$($binding_route:tt)*]
                $(, review: $binding_review:ident)?
            };
        )* }
        internal { $($internal:tt)* }
    ) => {
        /// The complete canonical shard contents for one scope import.
        #[derive(Default)]
        pub struct ScopeShards<'a> {
            $(pub $export_field: &'a [$export_type],)*
            $(pub $canonical_field: &'a [$canonical_type],)*
            $(pub $binding_field: &'a [$binding_type],)*
        }

        impl StateStore {
            /// Puts the record shards of `shards` in place of each state file
            /// below the scope folder, writes one Requirement review record
            /// for each Rule that cites a Requirement whose statement the
            /// import changes, and gives the number of records of `shards`
            /// that it writes. The import removes review state that `shards`
            /// cannot hold, so a caller first calls `ensure_review_portable`.
            pub fn import_scope(
                &self,
                scope: &ScopeId,
                shards: &ScopeShards<'_>,
            ) -> anyhow::Result<usize> {
                self.ensure_writable()?;
                self.with_staged_import(|store| {
                    validate_threads(shards.threads)?;
                    $(ensure_slice_within_read_budget(shards.$export_field)?;)*
                    $(ensure_slice_within_read_budget(shards.$binding_field)?;)*
                    $(ensure_slice_within_read_budget(shards.$canonical_field)?;)*

                    let mut records = Vec::new();
                    let mut kinds = Vec::new();
                    $(collect_node_ids!(
                        records, kinds, shards, $export_field, [$($export_node)*]
                    );)*
                    store.ensure_import_ids_unique(scope, records, &kinds)?;
                    $(ensure_binding_assignable!(
                        store, scope, shards, verification, $($binding_graph)+,
                        $binding_field, $binding_path, $binding_strategy, $binding_import
                    );)*
                    $(ensure_binding_assignable!(
                        store, scope, shards, implementation, $($binding_graph)+,
                        $binding_field, $binding_path, $binding_strategy, $binding_import
                    );)*
                    $(ensure_assignable!(
                        store, scope, shards, $canonical_field, $canonical_path,
                        $canonical_strategy, $canonical_import
                    );)*

                    // A scope with review records has no export, so no imported
                    // Resolution has a review acceptance.
                    super::resolution_decisions::ensure_resolution_decisions(
                        shards.resolutions, |_| Ok(false), shards.questions, shards.rules,
                    )?;
                    let reviews = super::import_reviews::ImportReviews::read(
                        store, scope, shards.requirements,
                    )?;
                    store.delete_state_keys_under(
                        &store.layout.scopes_dir().join(scope.as_str()),
                    )?;
                    let mut written = 0;
                    $(write_family!(
                        store, scope, shards, written, $export_variant, $export_field
                    );)*
                    $(write_binding!(
                        verification, store, scope, shards, written, $binding_variant,
                        $binding_field, $($binding_graph)+
                    );)*
                    $(write_binding!(
                        implementation, store, scope, shards, written, $binding_variant,
                        $binding_field, $($binding_graph)+
                    );)*
                    $(write_family!(
                        store, scope, shards, written, $canonical_variant, $canonical_field
                    );)*
                    reviews.write(store, scope)?;
                    Ok(written)
                })
            }
        }
    };
}

crate::families::family_table::record_family_rows!(define_imported_scope_shards);

impl StateStore {
    /// Runs a scope import in one section of the stage of this store. A live
    /// store refuses: the import replaces a scope folder shard by shard, and
    /// only the whole set of a stage publishes that as one change.
    #[rule("rule_scope_import_needs_a_staged_store")]
    fn with_staged_import<R>(
        &self,
        operation: impl FnOnce(&Self) -> anyhow::Result<R>,
    ) -> anyhow::Result<R> {
        crate::write_error::ensure!(
            Fault,
            matches!(
                self.access,
                Access::Staged { .. } | Access::StagedSection { .. }
            ),
            "a scope import needs a staged store of {}",
            self.layout.root()
        );
        self.with_repository_publication(operation)
    }
}

fn validate_threads(threads: &[Thread]) -> anyhow::Result<()> {
    for (index, thread) in threads.iter().enumerate() {
        if threads[..index]
            .iter()
            .any(|earlier| earlier.id == thread.id)
        {
            return Err(crate::refusal::refuse!(
                InvalidUpdate,
                "duplicate thread id {}",
                thread.id.as_str()
            ));
        }
        if thread.status != ThreadStatus::Active {
            continue;
        }
        if let Some(earlier) = threads[..index].iter().find(|earlier| {
            earlier.status == ThreadStatus::Active && earlier.parent == thread.parent
        }) {
            let node_type = serde_name(&thread.parent.node_type)?;
            return Err(crate::refusal::refuse!(
                InvalidUpdate,
                "multiple active threads for {} {}: {} and {}",
                node_type,
                thread.parent.node_id.as_str(),
                earlier.id.as_str(),
                thread.id.as_str()
            ));
        }
    }
    Ok(())
}
