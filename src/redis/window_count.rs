/// Hits counted in a fixed window by [`crate::redis::redis_interface::Redis::incr_window`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowCount {
    /// Hits counted in the window, this one included (1 for the first hit).
    pub count: u64,
    /// Seconds before the window closes and the count starts again (at least 1).
    pub remaining_seconds: u64,
}
