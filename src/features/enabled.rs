use std::collections::BTreeSet;
use std::sync::Arc;

/// Which flags a [`super::FeatureFlags`] enables (private to the module).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Enabled {
    /// `*`: every flag is on.
    All,
    /// The flags listed (possibly none).
    Listed(Arc<BTreeSet<String>>),
}
