// A new overload that the repeated call does not discard by arity keeps the
// failed attempt's key diverged (WP-4997, spec/ast.md §18.14.12), even when
// it fails for another reason and nothing but the route set differs. Every
// key below is diverged, except `q8<n8::K>` (see n8):
// - n1: the new candidate has a default argument, so one argument is enough.
// - n2: the new candidate requires two arguments at the second run (that
//   repeat is the same attempt), then a redeclaration adds a default
//   argument and the third run's call can take it.
// - n3: a call with two arguments, and a new candidate with one parameter
//   and a function parameter pack.
// - n4: the same with an ellipsis.
// - n5: a call with one argument and an explicit template argument list,
//   and a new candidate whose function parameter pack precedes a required
//   parameter: the explicit `<int>` gives the pack one element, so the
//   candidate requires two arguments, but that depends on the template
//   arguments, and a pack makes the candidate's arity unknown here.
// - n6: an `enable_if`-shaped second parameter, dependent on the deduced
//   `U`, with a default argument.
// - n7: a using-declaration brings in a candidate with one parameter.
// - n7b: a using-declaration brings in a candidate that requires two
//   arguments (that repeat is the same attempt), then a redeclaration in the
//   nominated namespace adds a default argument, which the
//   using-declaration makes visible ([dcl.fct.default]), and the third run
//   can take it.
// - n8: one call written with a pack expansion: the key for `T...` = `K`
//   calls with one argument and discards the new `g(const W2 &, int)` (not
//   diverged), the key for `K, K` calls with two and does not (diverged).
// - n9: a tooling client's shape (attempt-new-overload-arity.cpp a) with a
//   default argument on the new overload, which is viable, so the second
//   run fails later, at `fail`.
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: attempt-new-overload-diverge.refs

namespace n1 {
struct K {};
struct W {};
struct W2 {};
int g(const W &);
}
template <class T, class = decltype(g(*(const T *)nullptr))> constexpr bool q1(int) { return true; }
template <class T> constexpr bool q1(...) { return false; }
bool a1 = q1<n1::K>(0);
namespace n1 { int g(const W2 &, int = 0); }
bool a2 = q1<n1::K>(0);

namespace n2 {
struct K {};
struct W {};
struct W2 {};
int g(const W &);
}
template <class T, class = decltype(g(*(const T *)nullptr))> constexpr bool q2(int) { return true; }
template <class T> constexpr bool q2(...) { return false; }
bool b1 = q2<n2::K>(0);
namespace n2 { int g(const W2 &, int); }
bool b2 = q2<n2::K>(0);
namespace n2 { int g(const W2 &, int = 0); }
bool b3 = q2<n2::K>(0);

namespace n3 {
struct K {};
struct W {};
struct W2 {};
int g(const W &, int);
}
template <class T, class = decltype(g(*(const T *)nullptr, 0))> constexpr bool q3(int) { return true; }
template <class T> constexpr bool q3(...) { return false; }
bool c1 = q3<n3::K>(0);
namespace n3 { template <class... U> int g(const W2 &, U...); }
bool c2 = q3<n3::K>(0);

namespace n4 {
struct K {};
struct W {};
struct W2 {};
int g(const W &, int);
}
template <class T, class = decltype(g(*(const T *)nullptr, 0))> constexpr bool q4(int) { return true; }
template <class T> constexpr bool q4(...) { return false; }
bool d1 = q4<n4::K>(0);
namespace n4 { int g(const W2 &, ...); }
bool d2 = q4<n4::K>(0);

template <class> int g(void *, void *, void *);
namespace n5 {
struct K {};
struct W {};
struct W2 {};
template <class> int g(const W &);
}
template <class T, class = decltype(g<int>(*(const T *)nullptr))> constexpr bool q5(int) { return true; }
template <class T> constexpr bool q5(...) { return false; }
bool e1 = q5<n5::K>(0);
namespace n5 { template <class... U> int g(U..., const W2 &); }
bool e2 = q5<n5::K>(0);

namespace n6 {
template <bool, class T = void> struct enable_if {};
template <class T> struct enable_if<true, T> { using type = T; };
struct K {};
struct W {};
int g(const W &);
}
template <class T, class = decltype(g(*(const T *)nullptr))> constexpr bool q6(int) { return true; }
template <class T> constexpr bool q6(...) { return false; }
bool f1 = q6<n6::K>(0);
namespace n6 { template <class U> int g(const U *, typename enable_if<sizeof(U) != 0, int>::type = 0); }
bool f2 = q6<n6::K>(0);

namespace n7m { struct W2 {}; int g(const W2 &); }
namespace n7 {
struct K {};
struct W {};
int g(const W &);
}
template <class T, class = decltype(g(*(const T *)nullptr))> constexpr bool q7(int) { return true; }
template <class T> constexpr bool q7(...) { return false; }
bool g1 = q7<n7::K>(0);
namespace n7 { using n7m::g; }
bool g2 = q7<n7::K>(0);

namespace n7bm { struct W2 {}; int g(const W2 &, int); }
namespace n7b {
struct K {};
struct W {};
int g(const W &);
}
template <class T, class = decltype(g(*(const T *)nullptr))> constexpr bool q7b(int) { return true; }
template <class T> constexpr bool q7b(...) { return false; }
bool h1 = q7b<n7b::K>(0);
namespace n7b { using n7bm::g; }
bool h2 = q7b<n7b::K>(0);
namespace n7bm { int g(const W2 &, int = 0); }
bool h3 = q7b<n7b::K>(0);

namespace n8 {
struct K {};
struct W {};
struct W2 {};
int g(const W &);
int g(const W &, const W &);
}
template <class... T> struct L {};
template <class... T, class = decltype(g(*(const T *)nullptr...))> constexpr bool q8(L<T...>) { return true; }
template <class... T> constexpr bool q8(...) { return false; }
bool i1 = q8(L<n8::K>{});
bool j1 = q8(L<n8::K, n8::K>{});
namespace n8 { int g(const W2 &, int); }
bool i2 = q8(L<n8::K>{});
bool j2 = q8(L<n8::K, n8::K>{});

namespace n9 {
struct Val;
struct K {};
template <typename T> Val toJSON(const T *);
struct Val {
  Val(const Val &) {}
  Val(...) {}
  template <typename T, typename = decltype(toJSON(*(const T *)nullptr), fail(*(const T *)nullptr))>
  Val(const T &) {}
};
void use1(const K &k) { Val c(k); }
template <typename T> Val toJSON(const T &, int = 0);
void use2(const K &k) { Val c(k); }
}
