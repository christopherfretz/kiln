// [temp.arg.nontype], [temp.type]: distinct floating-point values (including
// adjacent values, different types, signed zeros, infinities, NaNs, and
// class-type subobjects) and union values whose active members are distinct
// anonymous structs produce distinct specializations (WP-3883, WP-3884).
//@ expect: compile-ok
//@ strict-diags
//@ std: c++20
template <auto V> struct S {};
struct F { double d; };
union U {
  struct { int x; int y; };
  struct { int p; int q; };
  struct { int r; int s; };
  int named;
};
union U2 {
  union {
    struct { int a; };
    struct { int b; };
  };
  int z;
};

static_assert(!__is_same(S<1.0>, S<1.0000000000000002>));
static_assert(!__is_same(S<1.0>, S<1.0f>));
static_assert(!__is_same(S<1.0f>, S<1.0000001f>));
static_assert(!__is_same(S<1.0>, S<1.0L>));
static_assert(!__is_same(S<0.0>, S<-0.0>));
static_assert(!__is_same(S<__builtin_inf()>, S<-__builtin_inf()>));
static_assert(!__is_same(S<__builtin_inf()>, S<__builtin_inff()>));
static_assert(!__is_same(S<F{0.1}>, S<F{0.10000000000000002}>));
static_assert(!__is_same(S<U{.x = 1}>, S<U{.p = 1}>));
static_assert(!__is_same(S<U{.p = 1}>, S<U{.r = 1}>));
static_assert(!__is_same(S<U{.x = 1}>, S<U{.r = 1}>));
static_assert(!__is_same(S<U{.x = 1}>, S<U{.named = 1}>));
static_assert(!__is_same(S<U2{.a = 1}>, S<U2{.b = 1}>));
static_assert(!__is_same(S<U2{.a = 1}>, S<U2{.z = 1}>));
