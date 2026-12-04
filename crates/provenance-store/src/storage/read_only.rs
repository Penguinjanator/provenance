//! The read-only adapter: the views of another adapter, and no write.
//!
//! A copy of state that its home keeps elsewhere, such as a pull of a hosted
//! project, reads through this adapter. Each read is the read of the adapter
//! below it. Each write set is refused before any key lands, with the
//! refusal that the adapter was made with, a set with no key too.

use super::{PublishFailure, StateStorage, StateView, StorageError, WriteSet};
use std::sync::Arc;

/// The views of `inner`, with each write set refused.
pub struct ReadOnlyStorage {
    inner: Arc<dyn StateStorage>,
    refusal: Box<dyn Fn() -> anyhow::Error + Send + Sync>,
}

impl ReadOnlyStorage {
    /// Reads through `inner`; each publish fails with the error that
    /// `refusal` makes.
    pub fn new(
        inner: Arc<dyn StateStorage>,
        refusal: impl Fn() -> anyhow::Error + Send + Sync + 'static,
    ) -> Self {
        Self {
            inner,
            refusal: Box::new(refusal),
        }
    }
}

impl std::fmt::Debug for ReadOnlyStorage {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ReadOnlyStorage")
            .field("inner", &self.inner)
            .finish_non_exhaustive()
    }
}

impl StateStorage for ReadOnlyStorage {
    fn read_view(&self) -> Result<StateView, StorageError> {
        self.inner.read_view()
    }

    fn publish(&self, _writes: WriteSet) -> Result<(), PublishFailure> {
        Err(PublishFailure::Refused((self.refusal)()))
    }
}
