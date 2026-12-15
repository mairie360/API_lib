mod cleanup;
pub mod db_setup;
pub mod http_setup;
pub mod isolated;
pub mod queries_setup;
pub mod redis_setup;

/// The `testcontainers` version this crate starts its containers with, re-exported so that an API
/// names the types the helpers return (`ContainerAsync<GenericImage>` of
/// [`redis_setup::start_acl_redis_container`]) without a `testcontainers` dependency of its own:
/// two versions in one test binary would not unify, and each bump had to land in every API.
pub use testcontainers;
