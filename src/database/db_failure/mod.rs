//! Database failures seen by the handlers (MAIR-421, moved from the APIs in MAIR-1245).
//!
//! A handler used to turn every database error into one status chosen by its author
//! (`map_err(|_| …)`): a constraint violation, an unreachable server and a bug all became the same
//! `404` or `400`, and nothing reached the logs. [`classify_db_failure`] sorts an
//! [`crate::error::ApiLibError`] by what the client can do about it, and [`log_db_failure`] also
//! writes the cause through `tracing` (into the request span when the telemetry is on), so a `500`
//! always has an exploitable cause in the logs. The APIs re-export them as `db_error::{classify,
//! log, DbFailure}` and map each [`DbFailure`] to a variant of their handler's error enum.
mod classify;
pub use classify::classify_db_failure;
mod failure;
pub use failure::DbFailure;
mod log;
pub use log::log_db_failure;
