use std::collections::BTreeSet;
use std::fmt;
use std::sync::Arc;

use super::is_valid_flag_name;
use crate::env_manager::get_env_var;

/// Environment variable listing the enabled feature flags, read once at startup.
///
/// A comma-separated list of flag names (each entry trimmed, empty entries ignored), or exactly
/// `*` for every flag. Unset or empty: every flag is off. Deploiment sets `*` in dev and staging
/// and the validated list in prod; the local and test stacks set `*`.
pub const FEATURE_FLAGS_ENV: &str = "FEATURE_FLAGS";

#[derive(Debug, Clone, PartialEq, Eq)]
enum Enabled {
    /// `*`: every flag is on.
    All,
    /// The flags listed (possibly none).
    Listed(Arc<BTreeSet<String>>),
}

/// The feature flags enabled on this instance (MAIR-1461).
///
/// Build it **once** in `main` with [`Self::from_env`] and register it as app data
/// (`web::Data::new(flags)`): [`super::feature_gate`] reads it from there, and a handler can ask
/// [`Self::is_enabled`] through the same `web::Data<FeatureFlags>`.
///
/// A name that no code checks enables nothing; a name that is not lowercase kebab-case (or is a
/// ticket number) is ignored with a warning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeatureFlags {
    enabled: Enabled,
}

impl Default for FeatureFlags {
    /// Every flag off, like an unset [`FEATURE_FLAGS_ENV`].
    fn default() -> Self {
        Self::none()
    }
}

impl FeatureFlags {
    /// Every flag on (`FEATURE_FLAGS=*`).
    #[must_use]
    pub const fn all() -> Self {
        Self {
            enabled: Enabled::All,
        }
    }

    /// Every flag off (`FEATURE_FLAGS` unset or empty).
    #[must_use]
    pub fn none() -> Self {
        Self {
            enabled: Enabled::Listed(Arc::new(BTreeSet::new())),
        }
    }

    /// Reads [`FEATURE_FLAGS_ENV`]; unset means every flag off. Never panics.
    #[must_use]
    pub fn from_env() -> Self {
        get_env_var(FEATURE_FLAGS_ENV).map_or_else(Self::none, |value| Self::parse(&value))
    }

    /// Parses a value of [`FEATURE_FLAGS_ENV`]: exactly `*` (surrounding spaces ignored) enables
    /// every flag; otherwise each comma-separated entry is trimmed, empty entries are ignored and
    /// an invalid name (see [`super::is_valid_flag_name`], a `*` among other entries included) is
    /// ignored with a warning naming its position and length. Never panics.
    #[must_use]
    pub fn parse(value: &str) -> Self {
        if value.trim() == "*" {
            return Self::all();
        }
        let mut names = BTreeSet::new();
        for (position, entry) in value.split(',').map(str::trim).enumerate() {
            if entry.is_empty() {
                continue;
            }
            if is_valid_flag_name(entry) {
                names.insert(entry.to_owned());
            } else {
                tracing::warn!(
                    variable = FEATURE_FLAGS_ENV,
                    position,
                    length = entry.len(),
                    "invalid feature flag name ignored: lowercase kebab-case, never a ticket number"
                );
            }
        }
        Self {
            enabled: Enabled::Listed(Arc::new(names)),
        }
    }

    /// Whether the flag `name` is enabled.
    #[must_use]
    pub fn is_enabled(&self, name: &str) -> bool {
        match &self.enabled {
            Enabled::All => true,
            Enabled::Listed(names) => names.contains(name),
        }
    }

    /// Whether every flag is enabled (`*`).
    #[must_use]
    pub const fn enables_all(&self) -> bool {
        matches!(self.enabled, Enabled::All)
    }

    /// The flags listed, in alphabetical order; empty when none is, and when [`Self::enables_all`]
    /// (`*` lists no name). The [`fmt::Display`] of the value tells both cases apart for a startup
    /// log line.
    #[must_use]
    pub fn enabled_names(&self) -> Vec<&str> {
        match &self.enabled {
            Enabled::All => Vec::new(),
            Enabled::Listed(names) => names.iter().map(String::as_str).collect(),
        }
    }
}

impl fmt::Display for FeatureFlags {
    /// `all`, `none` or the enabled names separated by `, `.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.enables_all() {
            return f.write_str("all");
        }
        let names = self.enabled_names();
        if names.is_empty() {
            f.write_str("none")
        } else {
            f.write_str(&names.join(", "))
        }
    }
}
