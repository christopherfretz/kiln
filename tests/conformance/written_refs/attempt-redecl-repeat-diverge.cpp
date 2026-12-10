// Redeclarations between two runs of one failed `Deduction` identity that
// change what the run does keep the key diverged (WP-4985, spec/ast.md
// §18.14.12): comparing a found function modulo redeclaration identity
// (attempt-redecl-repeat*.cpp) does not hide them. Every `qN<...>(0)` pair
// below marks its key `diverged`, but arity discards q8's new `g`:
// - q1: a redeclaration adds a default argument, so `g` becomes viable and
//   the second run fails later, at `fail`;
// - q2: a function template redeclaration adds a default template argument,
//   with the same effect;
// - q3: an `auto` function is defined between the runs (the first fails at
//   its use before deduction, the second at `fail`);
// - q4: the same for an `auto` function template;
// - q5: the deduced return type of the definition makes the next call fail
//   (`s(B)`), so both runs fail but at different entries;
// - q6: a new `toJSON` overload declared between the runs (the shape of
//   attempt-redecl-repeat.cpp);
// - q7: a `constexpr` function defined between the runs makes `I<c(T{})>`
//   constant;
// - q8: a using-declaration brings a `g` needing two arguments (WP-4997);
// - q9: a hidden friend redeclared at namespace scope is found by another
//   route (`adl-friend` then `adl-ns`);
// - q10: a second `using m::v;` is another using-shadow, compared by
//   identity;
// - q11: a redeclaration of an undeduced `auto` function adds a default
//   argument: the first run fails by arity, the second at the use before
//   deduction, and kiln records one failure reason for both, so only the
//   found declarations' default arguments tell the runs apart;
// - q12: an out-of-line definition of a private static member function
//   adds a default argument: the first run fails by arity, the second by
//   access;
// - q13: a redeclaration adds a default argument that still leaves `k` not
//   viable for one argument: both runs fail at `k` alike, but a default
//   argument added between the runs is a difference whatever it changes;
// - q14: an attribute added by a redeclaration (`deprecated` here; an
//   `unavailable` or `enable_if` one can change viability) is a difference.
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: attempt-redecl-repeat-diverge.refs

namespace q1n {
struct K {};
int g(const K &, int);
}
template <class T, class = decltype(g(*(const T *)nullptr), fail(*(const T *)nullptr))> constexpr bool q1(int) { return true; }
template <class T> constexpr bool q1(...) { return false; }
bool a1 = q1<q1n::K>(0);
namespace q1n { int g(const K &, int = 0); }
bool a2 = q1<q1n::K>(0);

namespace q2n {
struct K {};
template <class T, class U> int g(const T &);
}
template <class T, class = decltype(g(*(const T *)nullptr), fail(*(const T *)nullptr))> constexpr bool q2(int) { return true; }
template <class T> constexpr bool q2(...) { return false; }
bool b1 = q2<q2n::K>(0);
namespace q2n { template <class T, class U = int> int g(const T &); }
bool b2 = q2<q2n::K>(0);

namespace q3n {
struct K {};
auto r(const K &);
}
template <class T, class = decltype(r(*(const T *)nullptr), fail(*(const T *)nullptr))> constexpr bool q3(int) { return true; }
template <class T> constexpr bool q3(...) { return false; }
bool c1 = q3<q3n::K>(0);
namespace q3n { auto r(const K &) { return 0; } }
bool c2 = q3<q3n::K>(0);

namespace q4n {
struct K {};
template <class T> auto r(const T &);
}
template <class T, class = decltype(r(*(const T *)nullptr), fail(*(const T *)nullptr))> constexpr bool q4(int) { return true; }
template <class T> constexpr bool q4(...) { return false; }
bool d1 = q4<q4n::K>(0);
namespace q4n { template <class T> auto r(const T &) { return 0; } }
bool d2 = q4<q4n::K>(0);

namespace q5n {
struct K {};
struct A {};
struct B {};
int s(A);
auto r(const K &);
}
template <class T, class = decltype(s(r(*(const T *)nullptr)))> constexpr bool q5(int) { return true; }
template <class T> constexpr bool q5(...) { return false; }
bool e1 = q5<q5n::K>(0);
namespace q5n { auto r(const K &) { return B{}; } }
bool e2 = q5<q5n::K>(0);

namespace q6n {
template <class T> struct It { bool operator!=(const It &) const; };
template <class T> struct O {};
struct V { template <class T, class = decltype(toJSON(*(const T *)nullptr), fail(*(const T *)nullptr))> V(const T &); };
bool operator!=(const V &, const V &);
struct K {};
template <class T> V toJSON(const O<T> &);
inline bool f1(It<K> x, It<K> y) { return x != y; }
template <class T> V toJSON(const It<T> &);
inline bool f2(It<K> x, It<K> y) { return x != y; }
}

namespace q7n {
struct K {};
constexpr int c(const K &);
}
template <int> struct I {};
template <class T, class = decltype(I<c(T{})>{}, fail(T{}))> constexpr bool q7(int) { return true; }
template <class T> constexpr bool q7(...) { return false; }
bool g1 = q7<q7n::K>(0);
namespace q7n { constexpr int c(const K &) { return 1; } }
bool g2 = q7<q7n::K>(0);

namespace q8m { template <class T> int g(const T &, int); }
namespace q8n {
struct K {};
struct W {};
int g(const W &);
}
template <class T, class = decltype(g(*(const T *)nullptr), fail(*(const T *)nullptr))> constexpr bool q8(int) { return true; }
template <class T> constexpr bool q8(...) { return false; }
bool h1 = q8<q8n::K>(0);
namespace q8n { using q8m::g; }
bool h2 = q8<q8n::K>(0);

namespace q9n {
struct K {};
struct W { friend int h(const W &, const K &, int *); };
}
template <class T, class = decltype(h(*(const q9n::W *)nullptr, *(const T *)nullptr, 1.0))> constexpr bool q9(int) { return true; }
template <class T> constexpr bool q9(...) { return false; }
bool i1 = q9<q9n::K>(0);
namespace q9n { int h(const W &, const K &, int *); }
bool i2 = q9<q9n::K>(0);

namespace q10m { struct W {}; int v(const W &); }
namespace q10n { struct K {}; }
template <class T, class = decltype(v(*(const T *)nullptr))> constexpr bool q10(int) { return true; }
template <class T> constexpr bool q10(...) { return false; }
namespace q10n { using q10m::v; }
bool j1 = q10<q10n::K>(0);
namespace q10n { using q10m::v; }
bool j2 = q10<q10n::K>(0);

namespace q11n { struct K {}; auto f(const K &, int); }
template <class T, class = decltype(f(*(const T *)nullptr))> constexpr bool q11(int) { return true; }
template <class T> constexpr bool q11(...) { return false; }
bool k1 = q11<q11n::K>(0);
namespace q11n { auto f(const K &, int = 0); }
bool k2 = q11<q11n::K>(0);

struct q12K {};
struct q12W { private: static int k(const q12K &, int); };
template <class T, class = decltype(T::k(q12K{}))> constexpr bool q12(int) { return true; }
template <class T> constexpr bool q12(...) { return false; }
bool l1 = q12<q12W>(0);
int q12W::k(const q12K &, int = 0) { return 0; }
bool l2 = q12<q12W>(0);

namespace q13n {
struct K {};
int k(const K &, int, int);
}
template <class T, class = decltype(k(*(const T *)nullptr))> constexpr bool q13(int) { return true; }
template <class T> constexpr bool q13(...) { return false; }
bool m1 = q13<q13n::K>(0);
namespace q13n { int k(const K &, int, int = 0); }
bool m2 = q13<q13n::K>(0);

namespace q14n { struct K {}; int g(const K &); }
template <class T, class = decltype(g(*(const T *)nullptr), fail(*(const T *)nullptr))> constexpr bool q14(int) { return true; }
template <class T> constexpr bool q14(...) { return false; }
bool n1 = q14<q14n::K>(0);
namespace q14n { [[deprecated]] int g(const K &); }
bool n2 = q14<q14n::K>(0);
