// [dcl.init.list]/3.2, /3.4, /3.9: `struct A { const A &r; };` is an aggregate whose member
// refers to its own type. `{a}` is the object `a` (or a copy of it), `{{a}}` a new `A` whose
// member is bound to `a`. Inside a template the pattern kept no node for the inner list,
// since the member is bound to `a` itself, and the instantiation read `{a}` (WP-6583).
// First digit: the object is `a` itself; second: its member is `a`.
//@ expect: run
//@ std: c++20
//@ args: -w
//@ stdout: template 01 01 01 01 01 01 01 01 01 01 01 01 00
//@ stdout: outside 01 01 01 01 01 01 01 01 01 01 01 01 00
//@ stdout: one pair 11 11 11 11
//@ stdout: base 01 01
extern "C" int printf(const char *, ...);
struct A { const A &r; };
struct H { const A &m; };
struct HR { A &&m; };
A &self() { static A a{{a}}; return a; }
int two(const A &x) { return (&x == &self()) * 10 + (&x.r == &self()); }
struct X { int v; };
struct Y : X { const X &r; };
#define FORMS(T, R)                                                                        \
  T member() { A &a = self(); H h{{{a}}}; return two(h.m); }                               \
  T rvalue_member() { A &a = self(); HR h{{{a}}}; return two(h.m); }                       \
  T copy_variable() { A &a = self(); const A &x = {{a}}; return two(x); }                  \
  T direct_variable() { A &a = self(); const A &x{{a}}; return two(x); }                   \
  T rvalue() { A &a = self(); A &&x = {{a}}; return two(x); }                              \
  T object() { A &a = self(); A x = {{a}}; return two(x); }                                \
  T direct_object() { A &a = self(); A x{{a}}; return two(x); }                            \
  T cast() { A &a = self(); return two(A{{a}}); }                                          \
  T allocated() { A &a = self(); return two(*new A{{a}}); }                                \
  T array() { A &a = self(); A x[1] = {{{a}}}; return two(x[0]); }                         \
  T argument() { A &a = self(); return two({{a}}); }                                       \
  T pointer_argument() { A &a = self(); int (*p)(const A &) = two; return p({{a}}); }       \
  T three() { A &a = self(); const A &x = {{{a}}}; return two(x); }                        \
  T one() { A &a = self(); const A &x = {a}; return two(x); }                              \
  T one_member() { A &a = self(); H h{{a}}; return two(h.m); }                             \
  T one_argument() { A &a = self(); return two({a}); }                                     \
  R back() { A &a = self(); return {a}; }                                                  \
  T base() {                                                                               \
    Y y{{1}, y};                                                                           \
    const Y &z = {{3}, {y}};                                                               \
    return ((const void *)&z == &y) * 10 + (&z.r == &y);                                   \
  }
namespace t { FORMS(template <class> int, template <class> const A &) }
namespace p { FORMS(int, const A &) }
int main() {
  printf("template %02d %02d %02d %02d %02d %02d %02d %02d %02d %02d %02d %02d %02d\n", t::member<int>(),
         t::rvalue_member<int>(), t::copy_variable<int>(), t::direct_variable<int>(), t::rvalue<int>(), t::object<int>(),
         t::direct_object<int>(), t::cast<int>(), t::allocated<int>(), t::array<int>(), t::argument<int>(),
         t::pointer_argument<int>(), t::three<int>());
  printf("outside %02d %02d %02d %02d %02d %02d %02d %02d %02d %02d %02d %02d %02d\n", p::member(), p::rvalue_member(),
         p::copy_variable(), p::direct_variable(), p::rvalue(), p::object(), p::direct_object(), p::cast(), p::allocated(),
         p::array(), p::argument(), p::pointer_argument(), p::three());
  printf("one pair %02d %02d %02d %02d\n", t::one<int>(), t::one_member<int>(), t::one_argument<int>(), two(t::back<int>()));
  printf("base %02d %02d\n", t::base<int>(), p::base());
}
