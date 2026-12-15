//! The APIs name the container types through the lib, not through a `testcontainers` dependency of
//! their own (a second version would not unify with the one the helpers return).

use mairie360_api_lib::test_setup::redis_setup::start_acl_redis_container;
use mairie360_api_lib::test_setup::testcontainers::{ContainerAsync, GenericImage};

const fn holds(_: &ContainerAsync<GenericImage>) {}

#[test]
fn the_container_types_of_the_helpers_are_reexported() {
    // Compiles only when the re-exported types are the ones the helper returns; the closure is never
    // called, so no container is started.
    let _keep_alive = || async {
        let (node, _config) = start_acl_redis_container().await;
        holds(&node);
    };
}
