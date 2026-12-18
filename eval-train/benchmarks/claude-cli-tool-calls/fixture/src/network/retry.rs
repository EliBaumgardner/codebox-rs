/// How many times a failed request is sent again before giving up.
pub const MAX_RETRIES: u32 = 5;

/// Milliseconds to wait before retry `attempt` (counted from 0).
pub fn backoff_ms(attempt: u32) -> u64 {
    100 * 2u64.pow(attempt)
}
