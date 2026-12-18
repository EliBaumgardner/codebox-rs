use crate::consts::{OFFSET, SCALE};

/// Scales `x` and shifts it.
pub fn compute(x: u32) -> u32 {
    x * SCALE + OFFSET
}

/// Halves `x`, rounding down.
pub fn halve(x: u32) -> u32 {
    x / 2
}
