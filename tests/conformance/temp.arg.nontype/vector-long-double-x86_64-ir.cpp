// `long double` (`x86_fp80`) vector constants on x86-64 must preserve all
// 10-byte lane payloads when frozen despite the 6 bytes of tail padding per
// 16-byte lane: IR constants, constant evaluation, and NTTP equivalence must
// match clang (WP-3913).
//@ std: c++20
//@ expect: ir
//@ args: --target=x86_64-unknown-linux-gnu
typedef long double ld2 __attribute__((vector_size(32)));
typedef long double ld3 __attribute__((ext_vector_type(3)));
struct LV { ld2 v; };
struct LV3 { ld3 v; };

constexpr LV g{{3.0L, 4.0L}};
constexpr LV3 g3{{1.5L, -2.25L, 0.0L}};
constexpr ld2 negz{0.0L, -0.0L};

template <class T, class U> constexpr bool same = false;
template <class T> constexpr bool same<T, T> = true;
template <auto V> struct X {};

static_assert(same<X<g.v>, X<ld2{3.0L, 4.0L}>>);
static_assert(!same<X<g.v>, X<ld2{0.0L, 0.0L}>>);
static_assert((g3.v + ld3{0, 0, 0}).x == 1.5L && (g3.v + ld3{0, 0, 0}).y == -2.25L
              && (g3.v + ld3{0, 0, 0}).z == 0.0L);
static_assert(same<X<negz>, X<ld2{0.0L, -0.0L}>>);
static_assert(!same<X<negz>, X<ld2{0.0L, 0.0L}>>);
#if __clang_major__ >= 20
static_assert(g.v[0] == 3.0L && g.v[1] == 4.0L);
static_assert(g3.v[0] == 1.5L && g3.v[1] == -2.25L && g3.v[2] == 0.0L);
static_assert(negz[0] == 0.0L && negz[1] == 0.0L);
#endif

static_assert(!same<X<ld2{1, 2}>, X<ld2{0, 0}>>);
static_assert(same<X<ld2{1, 2}>, X<ld2{1, 2}>>);
static_assert(!same<X<ld2{1.5L, -2.25L}>, X<ld2{1.5L, 2.25L}>>);
static_assert(!same<X<ld2{0.0L, 0.0L}>, X<ld2{0.0L, -0.0L}>>);
static_assert(!same<X<LV{{3, 4}}>, X<LV{{3, 5}}>>);
static_assert(!same<X<LV{{3, 4}}>, X<LV{{0, 0}}>>);
static_assert(!same<X<ld3{1, 2, 3}>, X<ld3{0, 0, 0}>>);
static_assert(!same<X<ld3{1, 2, 3}>, X<ld3{1, 2, 4}>>);
static_assert(!same<X<LV3{{1.5L, -2.25L, 0.0L}}>, X<LV3{{0.0L, 0.0L, 0.0L}}>>);

template <auto V> long double lane0() { return V[0]; }
template <auto V> long double lv_sum() { return V.v[0] + V.v[1]; }

long double use_globals() {
  return g.v[0] + g.v[1] + g3.v[0] + g3.v[1] + negz[0]
       + lane0<ld2{1, 2}>() + lane0<ld3{1.5L, -2.25L, 3.0L}>()
       + lv_sum<LV{{3, 4}}>() + lv_sum<LV3{{1.5L, -2.25L, 0.0L}}>();
}
