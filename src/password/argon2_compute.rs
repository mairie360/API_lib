use argon2::{
    password_hash::{
        self,
        phc::{Output, ParamsString, PasswordHash, Salt},
    },
    Algorithm, Argon2, Params, Version,
};

use super::argon2_memory::with_argon2_memory;

/// Computes the PHC hash of `password` with `salt`, exactly as `argon2`'s own
/// `PasswordHasher::hash_password_with_salt` does, but in a buffer of the pool instead of a
/// fresh allocation.
///
/// The PHC string is the same byte for byte (algorithm, version, parameters, salt, output), so
/// hashes made before and after this function verify alike, in this crate and in any other
/// argon2 implementation.
pub(super) fn compute_hash(
    algorithm: Algorithm,
    version: Version,
    params: Params,
    password: &[u8],
    salt: &[u8],
) -> password_hash::Result<PasswordHash> {
    let salt = Salt::new(salt)?;
    let output_len = params.output_len().unwrap_or(Params::DEFAULT_OUTPUT_LEN);
    let params_string = ParamsString::try_from(&params)?;
    let argon2 = Argon2::new(algorithm, version, params);

    let mut buffer = [0u8; Output::MAX_LENGTH];
    let out = buffer
        .get_mut(..output_len)
        .ok_or(password_hash::Error::OutputSize)?;
    with_argon2_memory(argon2.params().block_count(), |memory| {
        argon2.hash_password_into_with_memory(password, &salt, &mut *out, memory)
    })?;

    Ok(PasswordHash {
        algorithm: algorithm.ident(),
        version: Some(version.into()),
        params: params_string,
        salt: Some(salt),
        hash: Some(Output::new(out)?),
    })
}
