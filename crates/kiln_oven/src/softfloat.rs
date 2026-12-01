//! Software IEEE arithmetic for the formats Rust has no native type for
//! (binary16, bfloat16, x87 80-bit extended, binary128): unpack to a
//! 128-bit normalized significand, operate exactly enough (guard bits and
//! a sticky bit), round to nearest even on packing.

use std::cmp::Ordering;

use kiln_ast::consts::FloatKind;

use crate::kbc::Op;

pub(crate) mod math;

#[derive(Clone, Copy)]
struct Fmt {
    /// Precision (significand bits including the leading one).
    p: u32,
    ebits: u32,
    /// x87: the integer bit is stored.
    explicit: bool,
}

impl Fmt {
    fn of(kind: FloatKind) -> Fmt {
        match kind {
            FloatKind::Half => Fmt { p: 11, ebits: 5, explicit: false },
            FloatKind::BFloat16 => Fmt { p: 8, ebits: 8, explicit: false },
            FloatKind::Single => Fmt { p: 24, ebits: 8, explicit: false },
            FloatKind::Double => Fmt { p: 53, ebits: 11, explicit: false },
            FloatKind::X87Extended => Fmt { p: 64, ebits: 15, explicit: true },
            FloatKind::Quad => Fmt { p: 113, ebits: 15, explicit: false },
        }
    }

    fn bias(self) -> i32 {
        (1 << (self.ebits - 1)) - 1
    }

    fn emin(self) -> i32 {
        1 - self.bias()
    }

    /// Bits of the stored significand field.
    fn mfield(self) -> u32 {
        if self.explicit { self.p } else { self.p - 1 }
    }

    fn total(self) -> u32 {
        1 + self.ebits + self.mfield()
    }

    fn emask(self) -> u128 {
        (1 << self.ebits) - 1
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Val {
    Zero(bool),
    Inf(bool),
    /// Sign and fraction (the `p - 1` bits below the integer bit, quiet
    /// bit first) left-aligned at bit 127: a conversion keeps the sign
    /// and shifts the payload by the difference in precision, as
    /// `APFloat::convert` does.
    NaN(bool, u128),
    /// `m * 2^(e - 127)`, `m`'s top bit set.
    Fin(bool, i32, u128),
}

fn unpack(kind: FloatKind, a: u128) -> Val {
    let a = kiln_ast::consts::canonicalize_float_bits(kind, a);
    let f = Fmt::of(kind);
    let sign = a >> (f.total() - 1) & 1 == 1;
    let ef = (a >> f.mfield()) & f.emask();
    let field = a & ((1u128 << f.mfield()) - 1);
    let int_bit = 1u128 << (f.p - 1);
    let frac = if f.explicit { field & (int_bit - 1) } else { field };
    if ef == f.emask() {
        return if (!f.explicit || field & int_bit != 0) && frac == 0 {
            Val::Inf(sign)
        } else {
            Val::NaN(sign, frac << (129 - f.p))
        };
    }
    let (int, e0) = if ef == 0 {
        if field == 0 {
            return Val::Zero(sign);
        }
        (field, f.emin() - (f.p as i32 - 1))
    } else {
        let int = if f.explicit { field } else { field | 1 << (f.p - 1) };
        if int == 0 {
            return Val::Zero(sign);
        }
        (int, ef as i32 - f.bias() - (f.p as i32 - 1))
    };
    let lz = int.leading_zeros();
    Val::Fin(sign, e0 - lz as i32 + 127, int << lz)
}

fn pack_inf(f: Fmt, sign: bool) -> u128 {
    let s = u128::from(sign) << (f.total() - 1);
    let int = if f.explicit { 1 << (f.p - 1) } else { 0 };
    s | f.emask() << f.mfield() | int
}

/// The NaN of sign `sign` and fraction `frac` (aligned as in
/// [`Val::NaN`]), quiet: every operation that yields a NaN quiets it
/// (`APFloat` sets the quiet bit after shifting the payload, so a
/// signaling payload that truncates to nothing becomes the default NaN).
fn pack_nan(f: Fmt, sign: bool, frac: u128) -> u128 {
    let q = 1u128 << (f.p - 2);
    let int = if f.explicit { 1 << (f.p - 1) } else { 0 };
    let s = u128::from(sign) << (f.total() - 1);
    s | f.emask() << f.mfield() | int | q | frac >> (129 - f.p)
}

/// `APFloat::makeNaN()`: the default (positive, quiet, zero-payload) NaN
/// an invalid operation yields.
const DEFAULT_NAN: Val = Val::NaN(false, 1 << 127);

fn pack_zero(f: Fmt, sign: bool) -> u128 {
    u128::from(sign) << (f.total() - 1)
}

fn shr_sticky(x: u128, d: u32) -> u128 {
    if d == 0 {
        x
    } else if d >= 128 {
        u128::from(x != 0)
    } else {
        x >> d | u128::from(x & ((1u128 << d) - 1) != 0)
    }
}

/// A rounding-direction attribute (IEEE 754-2019 §4.3, C23 7.6.2
/// `FENV_ROUND`): the `round` field of a KBC float instruction's aux
/// (spec/oven.md "Floating point").
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Rm {
    /// roundTiesToEven (0, every operation outside a `FENV_ROUND` scope).
    Nearest,
    /// roundTowardPositive (1).
    Up,
    /// roundTowardNegative (2).
    Down,
    /// roundTowardZero (3).
    Zero,
    /// roundTiesToAway (4).
    Away,
}

impl Rm {
    /// The mode with aux code `c` ([`Rm::code`]).
    pub(crate) fn from_code(c: u32) -> Rm {
        match c & 7 {
            1 => Rm::Up,
            2 => Rm::Down,
            3 => Rm::Zero,
            4 => Rm::Away,
            _ => Rm::Nearest,
        }
    }

    /// The aux code: 0 for round to nearest even.
    pub(crate) fn code(self) -> u32 {
        self as u32
    }

    /// Whether a value of sign `sign` whose magnitude is past the
    /// largest finite one rounds to infinity (else to the largest finite
    /// value, IEEE 754-2019 §7.4).
    fn overflows_to_inf(self, sign: bool) -> bool {
        match self {
            Rm::Nearest | Rm::Away => true,
            Rm::Up => !sign,
            Rm::Down => sign,
            Rm::Zero => false,
        }
    }

    /// Whether the kept magnitude `kept` with remainder `rem` (of `half`
    /// for exactly half a unit) rounds away from zero.
    fn round_up(self, sign: bool, kept: u128, rem: u128, half: u128) -> bool {
        match self {
            Rm::Nearest => rem > half || (rem == half && kept & 1 == 1),
            Rm::Away => rem >= half && rem != 0,
            Rm::Up => rem != 0 && !sign,
            Rm::Down => rem != 0 && sign,
            Rm::Zero => false,
        }
    }
}

/// The largest finite value of sign `sign`.
fn pack_max(f: Fmt, sign: bool) -> u128 {
    let s = u128::from(sign) << (f.total() - 1);
    s | (f.emask() - 1) << f.mfield() | ((1u128 << f.mfield()) - 1)
}

/// Rounds `m * 2^(e - 127)` to the format, to nearest even.
fn pack(kind: FloatKind, sign: bool, e: i32, m: u128) -> u128 {
    pack_rm(kind, sign, e, m, Rm::Nearest)
}

/// Rounds `m * 2^(e - 127)` to the format in mode `rm`.
fn pack_rm(kind: FloatKind, sign: bool, e: i32, m: u128, rm: Rm) -> u128 {
    pack_rm_exact(kind, sign, e, m, rm).0
}

/// Rounds `m * 2^(e - 127)` to the format in mode `rm`, returning `(bits, ok)`
/// where `ok` is true iff the result is exact with neither overflow nor
/// underflow (LLVM `APFloat::opStatus == opOK`).
fn pack_rm_exact(kind: FloatKind, sign: bool, mut e: i32, mut m: u128, rm: Rm) -> (u128, bool) {
    let f = Fmt::of(kind);
    if m == 0 {
        return (pack_zero(f, sign), true);
    }
    let lz = m.leading_zeros();
    m <<= lz;
    e -= lz as i32;
    let mut shift = 128 - f.p;
    if e < f.emin() {
        shift += (f.emin() - e).min(200) as u32;
        e = f.emin();
    }
    let (mut kept, rem, half) = if shift >= 129 {
        (0u128, u128::from(m != 0), u128::MAX)
    } else if shift == 128 {
        (0u128, m, 1u128 << 127)
    } else {
        (m >> shift, m & ((1u128 << shift) - 1), 1u128 << (shift - 1))
    };
    let exact = rem == 0;
    if rm.round_up(sign, kept, rem, half) {
        kept += 1;
        if kept >> f.p != 0 {
            kept >>= 1;
            e += 1;
        }
    }
    if e > f.bias() {
        let r = if rm.overflows_to_inf(sign) { pack_inf(f, sign) } else { pack_max(f, sign) };
        return (r, false);
    }
    if kept == 0 {
        return (pack_zero(f, sign), false);
    }
    let normal = kept >> (f.p - 1) != 0;
    let biased = if normal { (e + f.bias()) as u128 } else { 0 };
    let field = if f.explicit { kept } else { kept & ((1u128 << (f.p - 1)) - 1) };
    (u128::from(sign) << (f.total() - 1) | biased << f.mfield() | field, exact)
}

fn repack(kind: FloatKind, v: Val) -> u128 {
    repack_rm(kind, v, Rm::Nearest)
}

fn repack_rm(kind: FloatKind, v: Val, rm: Rm) -> u128 {
    repack_rm_exact(kind, v, rm).0
}

fn repack_rm_exact(kind: FloatKind, v: Val, rm: Rm) -> (u128, bool) {
    let f = Fmt::of(kind);
    match v {
        Val::Zero(s) => (pack_zero(f, s), true),
        Val::Inf(s) => (pack_inf(f, s), true),
        Val::NaN(s, m) => (pack_nan(f, s, m), true),
        Val::Fin(s, e, m) => pack_rm_exact(kind, s, e, m, rm),
    }
}

pub(crate) fn is_nan(kind: FloatKind, a: u128) -> bool {
    matches!(unpack(kind, a), Val::NaN(..))
}

pub(crate) fn to_f64(kind: FloatKind, a: u128) -> f64 {
    f64::from_bits(repack(FloatKind::Double, unpack(kind, a)) as u64)
}

pub(crate) fn from_f64(kind: FloatKind, v: f64) -> u128 {
    repack(kind, unpack(FloatKind::Double, u128::from(v.to_bits())))
}

pub(crate) fn cast(from: FloatKind, to: FloatKind, a: u128) -> u128 {
    repack(to, unpack(from, a))
}

/// [`cast`] rounded in mode `rm`.
pub(crate) fn cast_rm(from: FloatKind, to: FloatKind, a: u128, rm: Rm) -> u128 {
    repack_rm(to, unpack(from, a), rm)
}

/// [`cast_rm`] with IEEE status (`ok` is false on inexact, overflow,
/// underflow, or a signaling NaN operand).
pub(crate) fn cast_rm_exact(from: FloatKind, to: FloatKind, a: u128, rm: Rm) -> (u128, bool) {
    if from == to {
        return (a, true);
    }
    let snan = is_signaling(from, a);
    let (bits, ok) = repack_rm_exact(to, unpack(from, a), rm);
    (bits, !snan && ok)
}

pub(crate) fn cmp(kind: FloatKind, a: u128, b: u128) -> Option<Ordering> {
    let key = |v: Val| -> Option<(i8, i32, u128)> {
        Some(match v {
            Val::NaN(..) => return None,
            Val::Zero(_) => (0, 0, 0),
            Val::Inf(s) => (if s { -2 } else { 2 }, 0, 0),
            Val::Fin(s, e, m) => (if s { -1 } else { 1 }, e, m),
        })
    };
    let (x, y) = (key(unpack(kind, a))?, key(unpack(kind, b))?);
    Some(match x.0.cmp(&y.0) {
        Ordering::Equal if x.0 == 1 => (x.1, x.2).cmp(&(y.1, y.2)),
        Ordering::Equal if x.0 == -1 => (y.1, y.2).cmp(&(x.1, x.2)),
        o => o,
    })
}

pub(crate) fn from_int(kind: FloatKind, v: u128, signed: bool) -> u128 {
    from_int_rm(kind, v, signed, Rm::Nearest)
}

/// [`from_int`] rounded in mode `rm`.
pub(crate) fn from_int_rm(kind: FloatKind, v: u128, signed: bool, rm: Rm) -> u128 {
    from_int_rm_exact(kind, v, signed, rm).0
}

/// [`from_int_rm`] with IEEE status (`ok` is false on inexact or overflow).
pub(crate) fn from_int_rm_exact(kind: FloatKind, v: u128, signed: bool, rm: Rm) -> (u128, bool) {
    let neg = signed && (v as i128) < 0;
    let mag = if neg { (v as i128).unsigned_abs() } else { v };
    if mag == 0 {
        return (pack_zero(Fmt::of(kind), false), true);
    }
    pack_rm_exact(kind, neg, 127, mag, rm)
}

/// Truncation toward zero: `(negative, magnitude)`; `None` for
/// non-finite values or magnitudes of 2^128 and more.
pub(crate) fn trunc(kind: FloatKind, a: u128) -> Option<(bool, u128)> {
    match unpack(kind, a) {
        Val::Zero(s) => Some((s, 0)),
        Val::Fin(s, e, m) => {
            if e < 0 {
                Some((s, 0))
            } else if e >= 128 {
                None
            } else {
                Some((s, m >> (127 - e)))
            }
        }
        _ => None,
    }
}

/// `±mag` (`mag`: magnitude limbs, least significant first) rounded in
/// mode `rm` (`APFloat::convertFromAPInt`): the conversion of a `_BitInt`
/// wider than 128 bits.
pub(crate) fn from_limbs_rm(kind: FloatKind, neg: bool, mag: &[u64], rm: Rm) -> u128 {
    from_limbs_rm_exact(kind, neg, mag, rm).0
}

/// [`from_limbs_rm`] with IEEE status (`ok` is false on inexact or overflow).
pub(crate) fn from_limbs_rm_exact(kind: FloatKind, neg: bool, mag: &[u64], rm: Rm) -> (u128, bool) {
    let Some(top) = mag.iter().rposition(|&w| w != 0) else {
        return (pack_zero(Fmt::of(kind), false), true);
    };
    // `t`: the index of the magnitude's top bit.
    let t = top as u32 * 64 + mag[top].ilog2();
    let bit = |i: u32| -> u128 { u128::from(mag[(i / 64) as usize] >> (i % 64) & 1) };
    if t < 128 {
        let m = u128::from(mag[0]) | mag.get(1).map_or(0, |&w| u128::from(w) << 64);
        return pack_rm_exact(kind, neg, 127, m, rm);
    }
    // The top 128 bits, the lowest of them sticky for everything below.
    let lo = t - 127;
    let mut m = 0u128;
    for i in (lo..=t).rev() {
        m = m << 1 | bit(i);
    }
    let below = (0..lo).any(|i| bit(i) != 0);
    pack_rm_exact(kind, neg, t as i32, m | u128::from(below), rm)
}

/// Truncation toward zero into `n` limbs: `(negative, magnitude)`;
/// `None` for non-finite values or magnitudes of `2^(64 n)` and more.
pub(crate) fn trunc_limbs(kind: FloatKind, a: u128, n: usize) -> Option<(bool, Vec<u64>)> {
    let mut w = vec![0u64; n];
    match unpack(kind, a) {
        Val::Zero(s) => Some((s, w)),
        Val::Fin(s, e, m) => {
            if e < 0 {
                return Some((s, w));
            }
            if e <= 127 {
                let v = m >> (127 - e);
                w[0] = v as u64;
                if n > 1 {
                    w[1] = (v >> 64) as u64;
                }
                return Some((s, w));
            }
            // `m << (e - 127)`.
            let sh = (e - 127) as usize;
            if sh + 128 > n * 64 {
                return None;
            }
            let (q, r) = (sh / 64, (sh % 64) as u32);
            let limbs = [m as u64, (m >> 64) as u64];
            for (i, &x) in limbs.iter().enumerate() {
                w[q + i] |= x << r;
                if r != 0 && q + i + 1 < n {
                    w[q + i + 1] |= x >> (64 - r);
                }
            }
            Some((s, w))
        }
        _ => None,
    }
}

fn add(kind: FloatKind, x: Val, y: Val) -> Val {
    add_rm(kind, x, y, Rm::Nearest)
}

/// `x + y` before rounding; an exact zero sum of operands of opposite
/// signs is `-0` only when rounding downward (IEEE 754-2019 §6.3).
fn add_rm(kind: FloatKind, x: Val, y: Val, rm: Rm) -> Val {
    let down = rm == Rm::Down;
    match (x, y) {
        // The first NaN operand (`APFloat::addOrSubtractSpecials`).
        (Val::NaN(..), _) => x,
        (_, Val::NaN(..)) => y,
        (Val::Inf(a), Val::Inf(b)) => {
            if a == b {
                Val::Inf(a)
            } else {
                DEFAULT_NAN
            }
        }
        (Val::Inf(a), _) | (_, Val::Inf(a)) => Val::Inf(a),
        (Val::Zero(a), Val::Zero(b)) => Val::Zero(if down { a || b } else { a && b }),
        (Val::Zero(_), v) | (v, Val::Zero(_)) => v,
        (Val::Fin(sa, ea, ma), Val::Fin(sb, eb, mb)) => {
            let ((sa, ea, ma), (sb, eb, mb)) = if (ea, ma) >= (eb, mb) {
                ((sa, ea, ma), (sb, eb, mb))
            } else {
                ((sb, eb, mb), (sa, ea, ma))
            };
            let a = ma >> 1;
            let b = shr_sticky(mb >> 1 | (mb & 1), (ea - eb).min(200) as u32);
            let (s, m) = if sa == sb { (sa, a + b) } else { (sa, a - b) };
            if m == 0 {
                return Val::Zero(down);
            }
            let lz = m.leading_zeros();
            let _ = kind;
            Val::Fin(s, ea + 1 - lz as i32, m << lz)
        }
    }
}

fn mul(kind: FloatKind, x: Val, y: Val) -> Val {
    let p = Fmt::of(kind).p;
    match (x, y) {
        (Val::NaN(..), _) => x,
        (_, Val::NaN(..)) => y,
        (Val::Inf(_), Val::Zero(_)) | (Val::Zero(_), Val::Inf(_)) => DEFAULT_NAN,
        (Val::Inf(a), Val::Inf(b) | Val::Fin(b, ..)) | (Val::Fin(a, ..), Val::Inf(b)) => {
            Val::Inf(a != b)
        }
        (Val::Zero(a), Val::Zero(b) | Val::Fin(b, ..)) | (Val::Fin(a, ..), Val::Zero(b)) => {
            Val::Zero(a != b)
        }
        (Val::Fin(sa, ea, ma), Val::Fin(sb, eb, mb)) => {
            let (a, b) = (ma >> (128 - p), mb >> (128 - p));
            // 256-bit product.
            let (al, ah) = (a as u64 as u128, a >> 64);
            let (bl, bh) = (b as u64 as u128, b >> 64);
            let ll = al * bl;
            let mid = al * bh + ah * bl;
            let hh = ah * bh;
            let lo = ll.wrapping_add(mid << 64);
            let carry = u128::from(lo < ll);
            let hi = hh + (mid >> 64) + carry;
            let (t, m) = if hi != 0 {
                let lz = hi.leading_zeros();
                let m = if lz == 0 {
                    hi | u128::from(lo != 0)
                } else {
                    hi << lz | lo >> (128 - lz) | u128::from(lo << lz != 0)
                };
                (255 - lz as i32, m)
            } else {
                let lz = lo.leading_zeros();
                (127 - lz as i32, lo << lz)
            };
            Val::Fin(sa != sb, ea + eb - 2 * (p as i32 - 1) + t, m)
        }
    }
}

fn div(kind: FloatKind, x: Val, y: Val) -> Val {
    let p = Fmt::of(kind).p;
    match (x, y) {
        (Val::NaN(..), _) => x,
        (_, Val::NaN(..)) => y,
        (Val::Inf(_), Val::Inf(_)) | (Val::Zero(_), Val::Zero(_)) => DEFAULT_NAN,
        (Val::Inf(a), Val::Fin(b, ..) | Val::Zero(b)) => Val::Inf(a != b),
        (Val::Fin(a, ..) | Val::Zero(a), Val::Inf(b)) => Val::Zero(a != b),
        (Val::Zero(a), Val::Fin(b, ..)) => Val::Zero(a != b),
        (Val::Fin(a, ..), Val::Zero(b)) => Val::Inf(a != b),
        (Val::Fin(sa, ea, ma), Val::Fin(sb, eb, mb)) => {
            let (n, d) = (ma >> (128 - p), mb >> (128 - p));
            let (mut r, mut q) = (n, 0u128);
            for _ in 0..127 {
                q <<= 1;
                if r >= d {
                    r -= d;
                    q |= 1;
                }
                r <<= 1;
            }
            let m = q | u128::from(r != 0);
            let lz = m.leading_zeros();
            Val::Fin(sa != sb, ea - eb + 1 - lz as i32, m << lz)
        }
    }
}

/// `a op b` in `kind`.
pub(crate) fn bin(op: Op, kind: FloatKind, a: u128, b: u128) -> Option<u128> {
    bin_rm(op, kind, a, b, Rm::Nearest)
}

/// `a op b` in `kind`, rounded in mode `rm` (every format, binary32 and
/// binary64 included: the host's arithmetic only rounds to nearest).
pub(crate) fn bin_rm(op: Op, kind: FloatKind, a: u128, b: u128, rm: Rm) -> Option<u128> {
    bin_rm_exact(op, kind, a, b, rm).map(|(v, _)| v)
}

/// [`bin_rm`] with IEEE status (`ok` is true iff `APFloat::opStatus == opOK`:
/// exact, no overflow/underflow, no division by zero, no invalid operation
/// and no signaling NaN operand).
pub(crate) fn bin_rm_exact(
    op: Op,
    kind: FloatKind,
    a: u128,
    b: u128,
    rm: Rm,
) -> Option<(u128, bool)> {
    let snan = is_signaling(kind, a) || is_signaling(kind, b);
    let (x, y) = (unpack(kind, a), unpack(kind, b));
    let special_exc = match op {
        Op::FAdd => matches!((x, y), (Val::Inf(sa), Val::Inf(sb)) if sa != sb),
        Op::FSub => matches!((x, y), (Val::Inf(sa), Val::Inf(sb)) if sa == sb),
        Op::FMul => matches!((x, y), (Val::Inf(_), Val::Zero(_)) | (Val::Zero(_), Val::Inf(_))),
        Op::FDiv => matches!(
            (x, y),
            (Val::Inf(_), Val::Inf(_)) | (Val::Zero(_) | Val::Fin(..), Val::Zero(_))
        ),
        _ => return None,
    };
    let v = match op {
        Op::FAdd => add_rm(kind, x, y, rm),
        Op::FSub => add_rm(
            kind,
            x,
            match y {
                Val::Zero(s) => Val::Zero(!s),
                Val::Inf(s) => Val::Inf(!s),
                Val::Fin(s, e, m) => Val::Fin(!s, e, m),
                // A NaN keeps its sign (`APFloat::subtract`).
                n @ Val::NaN(..) => n,
            },
            rm,
        ),
        Op::FMul => mul(kind, x, y),
        Op::FDiv => div(kind, x, y),
        _ => return None,
    };
    let (bits, pack_ok) = repack_rm_exact(kind, v, rm);
    Some((bits, !snan && !special_exc && pack_ok))
}

/// `ilogb(a)` as `APFloat`'s `ilogb`: the unbiased exponent of a finite
/// nonzero value (of its normalized form for a subnormal); `i32::MIN + 1`
/// for zero, `i32::MAX` for infinity, `i32::MIN` for NaN.
pub(crate) fn ilogb(kind: FloatKind, a: u128) -> i32 {
    match unpack(kind, a) {
        Val::Fin(_, e, _) => e,
        Val::Zero(_) => i32::MIN + 1,
        Val::Inf(_) => i32::MAX,
        Val::NaN(..) => i32::MIN,
    }
}

/// `scalbn(a, n)` rounded to nearest even (`APFloat`'s `scalbn`): zero,
/// infinity and NaN unchanged.
pub(crate) fn scalbn(kind: FloatKind, a: u128, n: i64) -> u128 {
    match unpack(kind, a) {
        // Beyond +-2^17 every format has over- or underflowed already.
        Val::Fin(s, e, m) => pack(kind, s, (i64::from(e) + n.clamp(-1 << 17, 1 << 17)) as i32, m),
        _ => a,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(v: f64) -> u128 {
        u128::from(v.to_bits())
    }

    // [basic.fundamental]/12: the generic path agrees with native binary64.
    #[test]
    fn generic_matches_native_double() {
        let vals = [1.0, -2.5, 3.25, 1e-310, 1e300, 0.1, -0.0, 7.0e-20, 123_456_789.0];
        for &a in &vals {
            for &b in &vals {
                for (op, r) in
                    [(Op::FAdd, a + b), (Op::FSub, a - b), (Op::FMul, a * b), (Op::FDiv, a / b)]
                {
                    let got = bin(op, FloatKind::Double, d(a), d(b)).unwrap();
                    let want = d(r);
                    if r.is_nan() {
                        assert!(is_nan(FloatKind::Double, got));
                    } else {
                        assert_eq!(got, want, "{op:?} {a} {b}");
                    }
                }
            }
        }
        assert_eq!(from_int(FloatKind::Double, (-5i128) as u128, true), d(-5.0));
        assert_eq!(
            cast(FloatKind::Double, FloatKind::Single, d(0.1)),
            u128::from(0.1f32.to_bits())
        );
    }

    // FENV_ROUND (C23 7.6.2): binary32 `+ - *` of operands within a few
    // binades is exact in binary64, so each directed result is checked
    // against the exact value: up >= exact >= down, the two adjacent or
    // equal, toward zero the smaller magnitude, and nearest the host's.
    #[test]
    fn directed_rounding_brackets_exact() {
        let mut x = 0x2545_f491_4f6c_dd1du64;
        let mut next = || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let m = (x >> 40) as f32 / (1u64 << 24) as f32 + 0.5;
            let e = ((x >> 8) % 9) as i32 - 4;
            let v = m * 2f32.powi(e);
            if x & 1 == 1 { -v } else { v }
        };
        let f = |v: f32| u128::from(v.to_bits());
        let g = |b: u128| f64::from(f32::from_bits(b as u32));
        for _ in 0..20_000 {
            let (a, b) = (next(), next());
            for (op, exact) in [
                (Op::FAdd, f64::from(a) + f64::from(b)),
                (Op::FSub, f64::from(a) - f64::from(b)),
                (Op::FMul, f64::from(a) * f64::from(b)),
            ] {
                let r = |rm| g(bin_rm(op, FloatKind::Single, f(a), f(b), rm).unwrap());
                let (up, down, zero) = (r(Rm::Up), r(Rm::Down), r(Rm::Zero));
                assert!(down <= exact && exact <= up, "{op:?} {a} {b}");
                let nearest = match op {
                    Op::FAdd => a + b,
                    Op::FSub => a - b,
                    _ => a * b,
                };
                assert_eq!(r(Rm::Nearest), f64::from(nearest));
                if up == down {
                    assert_eq!(zero, exact);
                } else {
                    let lo = down as f32;
                    let succ = match lo {
                        0.0 => f32::from_bits(1),
                        v if v > 0.0 => f32::from_bits(v.to_bits() + 1),
                        v => f32::from_bits(v.to_bits() - 1),
                    };
                    assert_eq!(f64::from(succ), up, "{op:?} {a} {b}: not adjacent");
                    assert_eq!(zero, if exact > 0.0 { down } else { up });
                    let away = r(Rm::Away);
                    assert!(away == up || away == down);
                }
            }
        }
    }

    // Overflow goes to the largest finite value in the directions that
    // round toward zero, and an exact zero sum is -0 only downward.
    #[test]
    fn directed_overflow_and_zero_sign() {
        let k = FloatKind::Double;
        let max = d(f64::MAX);
        let up = bin_rm(Op::FAdd, k, max, max, Rm::Up).unwrap();
        assert_eq!(up, d(f64::INFINITY));
        assert_eq!(bin_rm(Op::FAdd, k, max, max, Rm::Down).unwrap(), max);
        assert_eq!(bin_rm(Op::FAdd, k, max, max, Rm::Zero).unwrap(), max);
        let nmax = d(-f64::MAX);
        assert_eq!(bin_rm(Op::FAdd, k, nmax, nmax, Rm::Up).unwrap(), nmax);
        assert_eq!(bin_rm(Op::FAdd, k, nmax, nmax, Rm::Down).unwrap(), d(f64::NEG_INFINITY));
        assert_eq!(bin_rm(Op::FSub, k, d(1.0), d(1.0), Rm::Down).unwrap(), d(-0.0));
        assert_eq!(bin_rm(Op::FSub, k, d(1.0), d(1.0), Rm::Up).unwrap(), d(0.0));
        assert_eq!(bin_rm(Op::FAdd, k, d(0.0), d(-0.0), Rm::Down).unwrap(), d(-0.0));
        assert_eq!(bin_rm(Op::FAdd, k, d(0.0), d(-0.0), Rm::Zero).unwrap(), d(0.0));
        let third = |rm| bin_rm(Op::FDiv, k, d(1.0), d(3.0), rm).unwrap();
        assert_eq!(third(Rm::Up), 0x3FD5_5555_5555_5556);
        assert_eq!(third(Rm::Down), 0x3FD5_5555_5555_5555);
        let x87max = pack_max(Fmt::of(FloatKind::X87Extended), false);
        assert_eq!(x87max, 0x7FFE_FFFF_FFFF_FFFF_FFFF);
        let tiny = bin_rm(Op::FMul, k, d(f64::MIN_POSITIVE), d(1e-300), Rm::Up).unwrap();
        assert_eq!(tiny, 1);
        assert_eq!(from_int_rm(FloatKind::Single, (1u128 << 24) + 1, false, Rm::Up), 0x4B80_0001);
        assert_eq!(cast_rm(k, FloatKind::Single, d(0.1), Rm::Down), 0x3DCC_CCCC);
    }

    // x87 extended: 1/3 has a 64-bit significand.
    #[test]
    fn x87_basics() {
        let one = from_int(FloatKind::X87Extended, 1, true);
        let three = from_int(FloatKind::X87Extended, 3, true);
        assert_eq!(one, 0x3FFF_8000_0000_0000_0000);
        let third = bin(Op::FDiv, FloatKind::X87Extended, one, three).unwrap();
        assert_eq!(third, 0x3FFD_AAAA_AAAA_AAAA_AAAB);
        assert_eq!(to_f64(FloatKind::X87Extended, third), 1.0 / 3.0);
    }

    // WP-3742: `*_exact` status checks match LLVM `APFloat::opStatus == opOK`.
    #[test]
    fn exact_status_matches_ieee() {
        let k = FloatKind::Double;
        assert!(bin_rm_exact(Op::FAdd, k, d(1.0), d(1.0), Rm::Nearest).unwrap().1);
        assert!(bin_rm_exact(Op::FSub, k, d(1.0), d(1.0), Rm::Nearest).unwrap().1);
        assert!(bin_rm_exact(Op::FMul, k, d(f64::MIN_POSITIVE), d(0.5), Rm::Nearest).unwrap().1);
        assert!(bin_rm_exact(Op::FAdd, k, d(f64::INFINITY), d(1.0), Rm::Nearest).unwrap().1);
        assert!(!bin_rm_exact(Op::FDiv, k, d(1.0), d(3.0), Rm::Nearest).unwrap().1);
        assert!(!bin_rm_exact(Op::FMul, k, d(f64::MAX), d(2.0), Rm::Nearest).unwrap().1);
        assert!(!bin_rm_exact(Op::FMul, k, d(f64::MIN_POSITIVE), d(1e-20), Rm::Nearest).unwrap().1);
        assert!(!bin_rm_exact(Op::FDiv, k, d(1.0), d(0.0), Rm::Nearest).unwrap().1);
        assert!(!bin_rm_exact(Op::FDiv, k, d(0.0), d(0.0), Rm::Nearest).unwrap().1);
        assert!(
            !bin_rm_exact(Op::FSub, k, d(f64::INFINITY), d(f64::INFINITY), Rm::Nearest).unwrap().1
        );
        let snan = make_nan(k, 1, true);
        let qnan = make_nan(k, 1, false);
        assert!(!bin_rm_exact(Op::FAdd, k, snan, d(1.0), Rm::Nearest).unwrap().1);
        assert!(bin_rm_exact(Op::FAdd, k, qnan, d(1.0), Rm::Nearest).unwrap().1);
        assert!(cast_rm_exact(k, FloatKind::Single, d(1.5), Rm::Nearest).1);
        assert!(!cast_rm_exact(k, FloatKind::Single, d(1.1), Rm::Nearest).1);
        assert!(!cast_rm_exact(k, FloatKind::Single, d(1e100), Rm::Nearest).1);
        assert!(!cast_rm_exact(k, FloatKind::Single, snan, Rm::Nearest).1);
        assert!(cast_rm_exact(k, FloatKind::Single, qnan, Rm::Nearest).1);
        assert!(from_int_rm_exact(FloatKind::Single, 16_777_216, true, Rm::Nearest).1);
        assert!(!from_int_rm_exact(FloatKind::Single, 16_777_217, true, Rm::Nearest).1);
        assert!(from_limbs_rm_exact(k, false, &[42, 0, 0], Rm::Nearest).1);
        assert!(!from_limbs_rm_exact(k, false, &[1, 0, 1], Rm::Nearest).1);
    }
}

/// The IEEE class of a value (`APFloat`'s `fltCategory`, with
/// `isDenormal` split out of the normal category).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Class {
    Zero,
    Subnormal,
    Normal,
    Inf,
    NaN,
}

/// The class of `a` as `APFloat` reads it: an x87 value whose explicit
/// integer bit disagrees with its exponent (pseudo-NaN, pseudo-infinity,
/// unnormal) is a NaN; a pseudo-denormal (integer bit set, exponent
/// zero) is normal.
pub(crate) fn classify(kind: FloatKind, a: u128) -> Class {
    let f = Fmt::of(kind);
    let ef = (a >> f.mfield()) & f.emask();
    let field = a & ((1u128 << f.mfield()) - 1);
    let int_bit = 1u128 << (f.p - 1);
    if ef == f.emask() {
        let frac = if f.explicit { field ^ int_bit } else { field };
        return if frac == 0 { Class::Inf } else { Class::NaN };
    }
    if ef == 0 {
        return match field {
            0 => Class::Zero,
            _ if f.explicit && field & int_bit != 0 => Class::Normal,
            _ => Class::Subnormal,
        };
    }
    if f.explicit && field & int_bit == 0 { Class::NaN } else { Class::Normal }
}

/// The sign bit of the format of `kind`.
pub(crate) fn sign_bit(kind: FloatKind) -> u128 {
    1u128 << (Fmt::of(kind).total() - 1)
}

/// Whether `a` is a signaling NaN (`APFloat::isSignaling`: a NaN whose
/// quiet bit is clear).
pub(crate) fn is_signaling(kind: FloatKind, a: u128) -> bool {
    let f = Fmt::of(kind);
    classify(kind, a) == Class::NaN && a & (1u128 << (f.p - 2)) == 0
}

/// `a` with its quiet bit set (`APFloat::makeQuiet` of a NaN; WP-403).
pub(crate) fn quiet(kind: FloatKind, a: u128) -> u128 {
    a | 1u128 << (Fmt::of(kind).p - 2)
}

/// Positive infinity.
pub(crate) fn inf(kind: FloatKind) -> u128 {
    pack_inf(Fmt::of(kind), false)
}

/// `APFloat`'s `makeNaN(SNaN, Negative = false, fill)`: the low
/// `precision - 1` bits of `fill`, the quiet bit set (or, signaling,
/// cleared, with the next bit set when nothing else is), and for x87 the
/// integer bit (a NaN, not a pseudo-NaN).
pub(crate) fn make_nan(kind: FloatKind, fill: u128, signaling: bool) -> u128 {
    let f = Fmt::of(kind);
    let quiet = 1u128 << (f.p - 2);
    let mut sig = fill & ((1u128 << (f.p - 1)) - 1);
    if signaling {
        sig &= !quiet;
        if sig == 0 {
            sig = quiet >> 1;
        }
    } else {
        sig |= quiet;
    }
    if f.explicit {
        sig |= 1 << (f.p - 1);
    }
    f.emask() << f.mfield() | sig
}
