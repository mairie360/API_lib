/// Environment variable listing the enabled feature flags, read once at startup.
///
/// A comma-separated list of flag names (each entry trimmed, empty entries ignored), or exactly
/// `*` for every flag. Unset or empty: every flag is off. Deploiment sets `*` in dev and staging
/// and the validated list in prod; the local and test stacks set `*`.
pub const FEATURE_FLAGS_ENV: &str = "FEATURE_FLAGS";
