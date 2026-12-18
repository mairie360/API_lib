//! Feature flags read at startup (MAIR-1461, epic MAIR-1457).
//!
//! Images are promoted from dev to prod without a rebuild, so a feature an image carries is
//! switched on by the environment, not at compile time: [`FeatureFlags::from_env`] reads
//! [`FEATURE_FLAGS_ENV`] once, and [`feature_gate`] answers `404` on the routes of a feature
//! that is off, as if they did not exist.
mod enabled;
mod feature_flags;
pub use feature_flags::FeatureFlags;
mod feature_flags_env;
pub use feature_flags_env::FEATURE_FLAGS_ENV;
mod feature_gate;
pub use feature_gate::feature_gate;
mod feature_gate_service;
pub use feature_gate_service::FeatureGateService;
mod feature_gate_transform;
pub use feature_gate_transform::FeatureGate;
mod flag_name;
pub use flag_name::is_valid_flag_name;
