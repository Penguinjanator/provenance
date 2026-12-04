//! The shared section: reads of canonical state that do not wait for each
//! other. A store in a shared section reads only; it refuses each write and
//! stage as an internal check.

use super::super::{Access, StateStore, Storage};
use provenance_macros::rule;
use std::sync::Arc;

/// How a store holds the live section.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SectionMode {
    /// The section of a write or a recovery: no other holder.
    #[default]
    Exclusive,
    /// The section of a read: other readers may hold it too.
    Shared,
}

impl StateStore {
    /// Runs `operation` in a shared section of this store and hands it the
    /// store that holds the section. A store that already holds a section,
    /// and a staged, read-only or view store, run `operation` as
    /// [`Self::with_repository_publication`] does.
    #[rule("rule_canonical_reads_share_the_publication_lock")]
    pub(crate) fn with_repository_read<R>(
        &self,
        operation: impl FnOnce(&Self) -> anyhow::Result<R>,
    ) -> anyhow::Result<R> {
        let Access::Lock = &self.access else {
            return self.with_repository_publication(operation);
        };
        match &self.storage {
            #[cfg(feature = "host")]
            Storage::Layout => crate::publication::with_repository_read_checked(
                &self.layout,
                || Ok(()),
                || {
                    operation(&self.section_store(Access::Section {
                        until: None,
                        view: None,
                        mode: SectionMode::Shared,
                    }))
                },
            ),
            Storage::Shared { lock, .. } => {
                crate::publication::with_read_section(&self.layout, lock.as_ref(), || {
                    operation(&self.section_store(Access::Section {
                        until: None,
                        view: Some(Arc::default()),
                        mode: SectionMode::Shared,
                    }))
                })
            }
        }
    }

    /// Refuses a write through a store in a shared section. Other readers
    /// hold the section too, so a write there could change what they read.
    pub(crate) fn ensure_not_shared(&self) -> anyhow::Result<()> {
        crate::write_error::ensure!(
            Fault,
            !matches!(
                self.access,
                Access::Section {
                    mode: SectionMode::Shared,
                    ..
                }
            ),
            "a store in a shared section of {} cannot write",
            self.layout.root()
        );
        Ok(())
    }
}
