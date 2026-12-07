//! Python's own behaviour, which CodeBox's `tree-eval` results depend on: `random.Random` seeded with a
//! string and its `shuffle`, `json.dumps`, float `repr`, `round` and the `.Nf` and `.N%` formats, so a
//! split, a cache key, a results file or a report written here is byte for byte the one `tree-eval` writes.

use std::fmt::Write as _;

use serde_json::Value;
use sha2::{Digest, Sha512};

const MT_N: usize = 624;
const MT_M: usize = 397;
const MATRIX_A: u32 = 0x9908_b0df;
const UPPER_MASK: u32 = 0x8000_0000;
const LOWER_MASK: u32 = 0x7fff_ffff;

pub struct PyRandom {
    state: [u32; MT_N],
    index: usize,
}

impl PyRandom {
    /// Seeds a Mersenne Twister generator using CPython's `str` seed algorithm (version 2).
    pub fn from_str_seed(seed: &str) -> PyRandom {
        let bytes = seed.as_bytes();
        let hash = Sha512::digest(bytes);
        let mut bytes_be = Vec::with_capacity(bytes.len() + hash.len());
        bytes_be.extend_from_slice(bytes);
        bytes_be.extend_from_slice(&hash);

        let mut key = Vec::with_capacity(bytes_be.len().div_ceil(4));
        let mut end = bytes_be.len();
        while end > 0 {
            let start = end.saturating_sub(4);
            let mut word = 0u32;
            for &b in &bytes_be[start..end] {
                word = (word << 8) | u32::from(b);
            }
            key.push(word);
            end = start;
        }
        while key.len() > 1 && *key.last().unwrap() == 0 {
            key.pop();
        }

        Self::init_by_array(&key)
    }

    fn init_genrand(seed: u32) -> [u32; MT_N] {
        let mut mt = [0u32; MT_N];
        mt[0] = seed;
        for mti in 1..MT_N {
            let prev = mt[mti - 1];
            mt[mti] = 1_812_433_253u32
                .wrapping_mul(prev ^ (prev >> 30))
                .wrapping_add(mti as u32);
        }
        mt
    }

    fn init_by_array(init_key: &[u32]) -> PyRandom {
        let mut mt = Self::init_genrand(19_650_218);
        let mut i: usize = 1;
        let mut j: usize = 0;
        let mut k = MT_N.max(init_key.len());

        while k > 0 {
            let prev = mt[i - 1];
            mt[i] = (mt[i] ^ (prev ^ (prev >> 30)).wrapping_mul(1_664_525))
                .wrapping_add(init_key[j])
                .wrapping_add(j as u32);
            i += 1;
            j += 1;
            if i >= MT_N {
                mt[0] = mt[MT_N - 1];
                i = 1;
            }
            if j >= init_key.len() {
                j = 0;
            }
            k -= 1;
        }

        for _ in 0..(MT_N - 1) {
            let prev = mt[i - 1];
            mt[i] =
                (mt[i] ^ (prev ^ (prev >> 30)).wrapping_mul(1_566_083_941)).wrapping_sub(i as u32);
            i += 1;
            if i >= MT_N {
                mt[0] = mt[MT_N - 1];
                i = 1;
            }
        }

        // Non-zero initial array guard matching CPython `_randommodule.c`.
        mt[0] = UPPER_MASK;
        PyRandom {
            state: mt,
            index: MT_N,
        }
    }

    fn genrand_uint32(&mut self) -> u32 {
        const MAG01: [u32; 2] = [0x0, MATRIX_A];

        if self.index >= MT_N {
            for kk in 0..(MT_N - MT_M) {
                let y = (self.state[kk] & UPPER_MASK) | (self.state[kk + 1] & LOWER_MASK);
                self.state[kk] = self.state[kk + MT_M] ^ (y >> 1) ^ MAG01[(y & 0x1) as usize];
            }
            for kk in (MT_N - MT_M)..(MT_N - 1) {
                let y = (self.state[kk] & UPPER_MASK) | (self.state[kk + 1] & LOWER_MASK);
                self.state[kk] =
                    self.state[kk - (MT_N - MT_M)] ^ (y >> 1) ^ MAG01[(y & 0x1) as usize];
            }
            let y = (self.state[MT_N - 1] & UPPER_MASK) | (self.state[0] & LOWER_MASK);
            self.state[MT_N - 1] = self.state[MT_M - 1] ^ (y >> 1) ^ MAG01[(y & 0x1) as usize];
            self.index = 0;
        }

        let mut y = self.state[self.index];
        self.index += 1;

        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c_5680;
        y ^= (y << 15) & 0xefc6_0000;
        y ^= y >> 18;
        y
    }

    /// Generates a random integer with `k` bits (`1 <= k <= 64`, or `0` for `k == 0`).
    pub fn getrandbits(&mut self, k: u32) -> u64 {
        if k == 0 {
            return 0;
        }
        assert!(k <= 64, "getrandbits supports 1 <= k <= 64, got {k}");
        if k <= 32 {
            return u64::from(self.genrand_uint32() >> (32 - k));
        }
        let low = u64::from(self.genrand_uint32());
        let remaining = k - 32;
        let high = u64::from(self.genrand_uint32() >> (32 - remaining));
        (high << 32) | low
    }

    /// Returns a random integer in `[0, n)` using CPython's `_randbelow_with_getrandbits`, or `0` if `n == 0`.
    pub fn randbelow(&mut self, n: usize) -> usize {
        if n == 0 {
            return 0;
        }
        let k = usize::BITS - n.leading_zeros();
        loop {
            let r = self.getrandbits(k) as usize;
            if r < n {
                return r;
            }
        }
    }

    /// Shuffles `items` in place with the same Fisher-Yates draws as CPython's `Random.shuffle`.
    pub fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            let j = self.randbelow(i + 1);
            items.swap(i, j);
        }
    }
}

/// Serializes `value` to JSON matching CPython's `json.dumps(value, sort_keys=..., indent=...)`.
pub fn json_dumps(value: &Value, sort_keys: bool, indent: Option<usize>) -> String {
    let mut out = String::new();
    write_json(&mut out, value, sort_keys, indent, 0);
    out
}

fn push_spaces(out: &mut String, count: usize) {
    for _ in 0..count {
        out.push(' ');
    }
}

fn write_item_prefix(out: &mut String, idx: usize, indent: Option<usize>, depth: usize) {
    if idx > 0 {
        out.push(',');
        if indent.is_none() {
            out.push(' ');
        }
    }
    if let Some(step) = indent {
        out.push('\n');
        push_spaces(out, (depth + 1) * step);
    }
}

fn write_closing_prefix(out: &mut String, indent: Option<usize>, depth: usize) {
    if let Some(step) = indent {
        out.push('\n');
        push_spaces(out, depth * step);
    }
}

fn write_json_str(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || ((c as u32) > 0x7e && (c as u32) <= 0xffff) => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c if (c as u32) > 0xffff => {
                let mut buf = [0u16; 2];
                for unit in c.encode_utf16(&mut buf) {
                    let _ = write!(out, "\\u{unit:04x}");
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn write_json(
    out: &mut String,
    value: &Value,
    sort_keys: bool,
    indent: Option<usize>,
    depth: usize,
) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                let _ = write!(out, "{i}");
            } else if let Some(u) = n.as_u64() {
                let _ = write!(out, "{u}");
            } else if let Some(f) = n.as_f64() {
                out.push_str(&float_repr(f));
            } else {
                out.push_str(&n.to_string());
            }
        }
        Value::String(s) => write_json_str(out, s),
        Value::Array(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push('[');
            for (idx, item) in items.iter().enumerate() {
                write_item_prefix(out, idx, indent, depth);
                write_json(out, item, sort_keys, indent, depth + 1);
            }
            write_closing_prefix(out, indent, depth);
            out.push(']');
        }
        Value::Object(map) => {
            if map.is_empty() {
                out.push_str("{}");
                return;
            }
            let mut entries: Vec<(&String, &Value)> = map.iter().collect();
            if sort_keys {
                entries.sort_by_key(|(a, _)| *a);
            }
            out.push('{');
            for (idx, (k, v)) in entries.into_iter().enumerate() {
                write_item_prefix(out, idx, indent, depth);
                write_json_str(out, k);
                out.push_str(": ");
                write_json(out, v, sort_keys, indent, depth + 1);
            }
            write_closing_prefix(out, indent, depth);
            out.push('}');
        }
    }
}

/// Formats `x` using CPython's `repr(float)` rules (with JSON `NaN`/`Infinity`/`-Infinity`).
pub fn float_repr(x: f64) -> String {
    if x.is_nan() {
        return "NaN".to_string();
    }
    if x.is_infinite() {
        return if x.is_sign_positive() {
            "Infinity".to_string()
        } else {
            "-Infinity".to_string()
        };
    }
    if x == 0.0 {
        return if x.is_sign_negative() {
            "-0.0".to_string()
        } else {
            "0.0".to_string()
        };
    }

    let sign = if x.is_sign_negative() { "-" } else { "" };
    let exp_str = format!("{:e}", x.abs());
    let (mantissa, exp_part) = exp_str.split_once('e').expect("scientific format has 'e'");
    let exp: i32 = exp_part.parse().expect("valid exponent");

    if (-4..16).contains(&exp) {
        let digits: String = mantissa.chars().filter(|&c| c != '.').collect();
        let len = digits.len() as i32;
        if exp < 0 {
            let zeros = (-exp - 1) as usize;
            format!("{sign}0.{}{digits}", "0".repeat(zeros))
        } else if exp < len - 1 {
            let split = (exp + 1) as usize;
            format!("{sign}{}.{}", &digits[..split], &digits[split..])
        } else {
            let zeros = (exp + 1 - len) as usize;
            format!("{sign}{digits}{}.0", "0".repeat(zeros))
        }
    } else {
        format!("{sign}{mantissa}e{exp:+03}")
    }
}

/// Rounds `x` to the nearest integer with halfway ties rounded to even, matching Python's `round(x)`.
pub fn round_half_even(x: f64) -> i64 {
    x.round_ties_even() as i64
}

/// Formats `x` with fixed `digits` decimal places using exact half-to-even rounding, matching `f"{x:.{digits}f}"`.
pub fn format_fixed(x: f64, digits: usize) -> String {
    if x.is_nan() {
        return "nan".to_string();
    }
    if x.is_infinite() {
        return if x.is_sign_negative() {
            "-inf".to_string()
        } else {
            "inf".to_string()
        };
    }

    let sign = if x.is_sign_negative() { "-" } else { "" };
    // 1100 fractional digits covers the exact decimal expansion of any finite f64 (min subnormal 2^-1074).
    const EXACT_PREC: usize = 1100;
    let exact = format!("{:.prec$}", x.abs(), prec = EXACT_PREC);
    let (int_part, frac_part) = exact.split_once('.').expect("fixed precision has '.'");

    if digits >= EXACT_PREC {
        return format!(
            "{sign}{int_part}.{frac_part}{}",
            "0".repeat(digits - EXACT_PREC)
        );
    }

    let frac = frac_part.as_bytes();
    let first = frac[digits];
    let round_up = if first > b'5' {
        true
    } else if first < b'5' {
        false
    } else if frac[digits + 1..].iter().any(|&b| b != b'0') {
        true
    } else {
        let last_kept = if digits > 0 {
            frac[digits - 1]
        } else {
            int_part.as_bytes().last().copied().unwrap_or(b'0')
        };
        (last_kept - b'0') % 2 == 1
    };

    let mut all = Vec::with_capacity(int_part.len() + digits + 1);
    all.extend_from_slice(int_part.as_bytes());
    all.extend_from_slice(&frac[..digits]);

    if round_up {
        let mut carry = true;
        for d in all.iter_mut().rev() {
            if *d == b'9' {
                *d = b'0';
            } else {
                *d += 1;
                carry = false;
                break;
            }
        }
        if carry {
            all.insert(0, b'1');
        }
    }

    let split = all.len() - digits;
    let int_str = std::str::from_utf8(&all[..split]).unwrap();
    if digits == 0 {
        format!("{sign}{int_str}")
    } else {
        let frac_str = std::str::from_utf8(&all[split..]).unwrap();
        format!("{sign}{int_str}.{frac_str}")
    }
}

/// Formats `x` as a percentage with `digits` decimal places, matching Python's `f"{x:.{digits}%}"`.
pub fn format_percent(x: f64, digits: usize) -> String {
    format!("{}%", format_fixed(x * 100.0, digits))
}
