// [temp.arg.nontype], [bit.cast]: on x86_64, x87 80-bit `long double`
// encodings canonicalize like LLVM `APFloat` when constructed via
// `__builtin_bit_cast`: pseudo-denormals (exp == 0, int_bit == 1) become
// canonical normals (exp == 1), and unnormals (exp in 1..0x7fff, int_bit == 0)
// become NaNs with exp == 0x7fff (matching pseudo-infinity / pseudo-NaN), so
// template-argument equivalence matches clang and non-canonical encodings
// never collide with canonical finite values (WP-3883).
//@ requires: target-x86_64
//@ expect: compile-ok
//@ strict-diags
//@ std: c++20

struct B {
  unsigned long long lo;
  unsigned short hi;
  unsigned short pad[3];
};
struct Bytes {
  unsigned char b[16];
};

template <auto V> struct S {};

constexpr unsigned short hi_of(unsigned long long lo, unsigned short hi) {
  long double x = __builtin_bit_cast(long double, B{lo, hi, {}});
  Bytes out = __builtin_bit_cast(Bytes, x);
  return static_cast<unsigned short>(out.b[8]) |
         (static_cast<unsigned short>(out.b[9]) << 8);
}

constexpr unsigned long long lo_of(unsigned long long lo, unsigned short hi) {
  long double x = __builtin_bit_cast(long double, B{lo, hi, {}});
  Bytes out = __builtin_bit_cast(Bytes, x);
  unsigned long long r = 0;
  for (int i = 0; i < 8; ++i)
    r |= static_cast<unsigned long long>(out.b[i]) << (8 * i);
  return r;
}

constexpr long double canon      = __builtin_bit_cast(long double, B{0x8000000000000000ull, 0x0001, {}});
constexpr long double pden       = __builtin_bit_cast(long double, B{0x8000000000000000ull, 0x0000, {}});
constexpr long double canon_frac = __builtin_bit_cast(long double, B{0x8000000000000001ull, 0x0001, {}});
constexpr long double pden_frac  = __builtin_bit_cast(long double, B{0x8000000000000001ull, 0x0000, {}});
constexpr long double neg_canon  = __builtin_bit_cast(long double, B{0x8000000000000000ull, 0x8001, {}});
constexpr long double neg_pden   = __builtin_bit_cast(long double, B{0x8000000000000000ull, 0x8000, {}});
constexpr long double half       = __builtin_bit_cast(long double, B{0x8000000000000000ull, 0x3ffe, {}});
constexpr long double unn        = __builtin_bit_cast(long double, B{0x4000000000000000ull, 0x3fff, {}});
constexpr long double unn_zero   = __builtin_bit_cast(long double, B{0x0000000000000000ull, 0x3fff, {}});
constexpr long double unn_pay    = __builtin_bit_cast(long double, B{0x0000000000000001ull, 0x3fff, {}});
constexpr long double unn_neg    = __builtin_bit_cast(long double, B{0x4000000000000000ull, 0xbfff, {}});
constexpr long double pinf       = __builtin_bit_cast(long double, B{0x0000000000000000ull, 0x7fff, {}});
constexpr long double neg_pinf   = __builtin_bit_cast(long double, B{0x0000000000000000ull, 0xffff, {}});
constexpr long double inf        = __builtin_bit_cast(long double, B{0x8000000000000000ull, 0x7fff, {}});
constexpr long double pnan       = __builtin_bit_cast(long double, B{0x0000000000000001ull, 0x7fff, {}});
constexpr long double pqnan      = __builtin_bit_cast(long double, B{0x4000000000000000ull, 0x7fff, {}});
constexpr long double neg_pqnan  = __builtin_bit_cast(long double, B{0x4000000000000000ull, 0xffff, {}});
constexpr long double qnan       = __builtin_bit_cast(long double, B{0xc000000000000000ull, 0x7fff, {}});
constexpr long double neg_qnan   = __builtin_bit_cast(long double, B{0xc000000000000000ull, 0xffff, {}});
constexpr long double qnan_pay   = __builtin_bit_cast(long double, B{0xc000000000000001ull, 0x7fff, {}});
constexpr long double snan       = __builtin_bit_cast(long double, B{0x8000000000000001ull, 0x7fff, {}});

// Pseudo-denormals are equivalent to their canonical normal form.
static_assert(__is_same(S<canon>, S<pden>));
static_assert(__is_same(S<canon_frac>, S<pden_frac>));
static_assert(__is_same(S<neg_canon>, S<neg_pden>));

// Unnormals canonicalize to exp == 0x7fff NaNs (never equal to finite values).
static_assert(!__is_same(S<unn>, S<half>));
static_assert(__is_same(S<unn>, S<pqnan>));
static_assert(__is_same(S<unn_neg>, S<neg_pqnan>));
static_assert(__is_same(S<unn_zero>, S<pinf>));
static_assert(__is_same(S<unn_pay>, S<pnan>));

// Pseudo-infinity and pseudo-NaNs remain distinct from canonical inf/NaNs.
static_assert(!__is_same(S<pinf>, S<inf>));
static_assert(!__is_same(S<pinf>, S<neg_pinf>));
static_assert(!__is_same(S<pqnan>, S<qnan>));
static_assert(!__is_same(S<pnan>, S<snan>));
static_assert(!__is_same(S<qnan>, S<neg_qnan>));
static_assert(!__is_same(S<qnan>, S<qnan_pay>));
static_assert(!__is_same(S<qnan>, S<snan>));

// Bit-cast roundtrip confirms the canonicalized representation.
static_assert(hi_of(0x8000000000000000ull, 0x0000) == 0x0001);
static_assert(lo_of(0x8000000000000000ull, 0x0000) == 0x8000000000000000ull);
static_assert(hi_of(0x8000000000000000ull, 0x8000) == 0x8001);
static_assert(hi_of(0x4000000000000000ull, 0x3fff) == 0x7fff);
static_assert(lo_of(0x4000000000000000ull, 0x3fff) == 0x4000000000000000ull);
static_assert(hi_of(0x0000000000000000ull, 0x3fff) == 0x7fff);
static_assert(lo_of(0x0000000000000000ull, 0x3fff) == 0x0000000000000000ull);
static_assert(hi_of(0x4000000000000000ull, 0xbfff) == 0xffff);
