use std::sync::{Mutex, PoisonError};

use argon2::{Block, Params};

use super::argon2_permit::MAX_CONCURRENT_ARGON2;

/// Memory buffers of finished argon2 operations, kept for the next ones.
///
/// One argon2id operation with the default parameters works in 19 MiB. Allocating them for
/// every hash means mapping fresh pages and taking one page fault per 4 KiB on each operation
/// (the images set `MALLOC_MMAP_THRESHOLD_`, so the allocator gives large buffers back to the
/// system instead of keeping them): with the ten backup codes of a second-factor confirmation,
/// that alone pushed the route past its latency budget. Only buffers of the default size are
/// kept, at most [`MAX_CONCURRENT_ARGON2`] of them: the most the permits let run at once, so the
/// pool never holds more than the bounded burst already did.
static POOL: Mutex<Vec<Vec<Block>>> = Mutex::new(Vec::new());

/// Blocks of one argon2 operation with the default parameters, the only size kept in the pool.
const POOLED_BLOCK_COUNT: usize = Params::DEFAULT.block_count();

/// Runs `work` on a buffer of `block_count` argon2 blocks, taken from the pool when one of that
/// size is free, then wiped and put back.
///
/// The buffer is zeroed before it returns to the pool, so the memory of one operation is never
/// left readable until the next one overwrites it.
pub(super) fn with_argon2_memory<R>(block_count: usize, work: impl FnOnce(&mut [Block]) -> R) -> R {
    let pooled = block_count == POOLED_BLOCK_COUNT;
    let mut buffer = pooled
        .then(|| POOL.lock().unwrap_or_else(PoisonError::into_inner).pop())
        .flatten()
        .unwrap_or_else(|| vec![Block::new(); block_count]);

    let result = work(&mut buffer);

    if pooled {
        buffer.fill(Block::new());
        let mut pool = POOL.lock().unwrap_or_else(PoisonError::into_inner);
        if pool.len() < MAX_CONCURRENT_ARGON2 {
            pool.push(buffer);
        }
    }
    result
}

/// Buffers waiting in the pool right now (tests).
#[must_use]
pub fn pooled_argon2_buffers() -> usize {
    POOL.lock().unwrap_or_else(PoisonError::into_inner).len()
}
