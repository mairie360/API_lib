//! The APIs name the container types through the lib, not through a `testcontainers` dependency of
//! their own (a second version would not unify with the one the helpers return).

use mairie360_api_lib::test_setup::redis_setup::start_acl_redis_container;
use mairie360_api_lib::test_setup::testcontainers::{ContainerAsync, GenericImage};

const fn holds(_: &ContainerAsync<GenericImage>) {}

/// Type-checked at compile time, never run: no container is started.
async fn keeps_the_helper_container_alive() {
    let (node, _config) = start_acl_redis_container().await;
    holds(&node);
}

#[test]
fn the_container_types_of_the_helpers_are_reexported() {
    // Compiles only when the re-exported types are the ones the helper returns.
    std::hint::black_box(keeps_the_helper_container_alive);
}
