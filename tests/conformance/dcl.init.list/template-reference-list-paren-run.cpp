// [dcl.init.general]/16.6.2.2 (P0960): the elements of a parenthesized aggregate
// initialization are copy-initialized, `{{i}}` by a temporary for a reference member
// ([dcl.init.list]/3.9-10), also inside a template whose types do not depend on `T`.
// kiln bound the member to `i` there, and refused an rvalue reference (WP-6583).
// Each digit: whether the member is the variable itself. Same type, then similar types.
//@ expect: run
//@ std: c++20
//@ args: -w
//@ stdout: template 00000 00000
//@ stdout: outside 00000 00000
//@ stdout: one pair 111 111
extern "C" int printf(const char *, ...);
template <class R> struct Agg { R r; int n; };
template <class T> int is(const T &r, const void *x) { return (const void *)&r == x; }
#define ROWS(E, INIT, C)                                                                      \
  E cast() { E##_e x = INIT; return is(Agg<C &>({{x}}, 2).r, &x); }                           \
  E named() { E##_e x = INIT; Agg<C &> s({{x}}, 2); return is(s.r, &x); }                     \
  E allocated() { E##_e x = INIT; Agg<C &> *s = new Agg<C &>({{x}}, 2); return is(s->r, &x); } \
  E array() { E##_e x = INIT; Agg<C &> s[1]({{{x}}, 2}); return is(s[0].r, &x); }             \
  E rvalue() { E##_e x = INIT; Agg<C &&> s({{x}}, 2); return is(s.r, &x); }                   \
  E cast_one() { E##_e x = INIT; return is(Agg<C &>({x}, 2).r, &x); }                         \
  E named_one() { E##_e x = INIT; Agg<C &> s({x}, 2); return is(s.r, &x); }                   \
  E allocated_one() { E##_e x = INIT; Agg<C &> *s = new Agg<C &>({x}, 2); return is(s->r, &x); }
int k;
using Similar = const int *const;
using Same = const int;
#define T1 template <class> int
#define T1_e int
#define P1 int
#define P1_e int
#define T2 template <class> int
#define T2_e int *
#define P2 int
#define P2_e int *
namespace same { namespace t { ROWS(T1, 1, Same) } namespace p { ROWS(P1, 1, Same) } }
namespace similar { namespace t { ROWS(T2, &k, Similar) } namespace p { ROWS(P2, &k, Similar) } }
int main() {
  printf("template %d%d%d%d%d %d%d%d%d%d\n", same::t::cast<int>(), same::t::named<int>(), same::t::allocated<int>(),
         same::t::array<int>(), same::t::rvalue<int>(), similar::t::cast<int>(), similar::t::named<int>(),
         similar::t::allocated<int>(), similar::t::array<int>(), similar::t::rvalue<int>());
  printf("outside %d%d%d%d%d %d%d%d%d%d\n", same::p::cast(), same::p::named(), same::p::allocated(), same::p::array(),
         same::p::rvalue(), similar::p::cast(), similar::p::named(), similar::p::allocated(), similar::p::array(),
         similar::p::rvalue());
  printf("one pair %d%d%d %d%d%d\n", same::t::cast_one<int>(), same::t::named_one<int>(), same::t::allocated_one<int>(),
         similar::t::cast_one<int>(), similar::t::named_one<int>(), similar::t::allocated_one<int>());
}
