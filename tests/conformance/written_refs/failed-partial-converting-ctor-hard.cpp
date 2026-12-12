// The hard-error twin of failed-partial-converting-ctor.cpp: the same
// scoped enumeration to class conversion, but inside the body of a
// function whose return type deduction needs it instantiated, outside the
// immediate context of the partial match ([temp.deduct.general]/8,
// [dcl.spec.auto.general]). It is diagnosed as an error, as clang
// does, not taken as a substitution failure (WP-5119).
//@ std: c++20
//@ expect: compile-fail
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-partial-converting-ctor-hard.refs
//@ diag: 17:74 error "no viable conversion from 'const X' to 'SV'"
//@ diag: 21:22 note "in instantiation of function template specialization 'call<P1, X>' requested here"

template <class T> T &&declval();
struct SV { SV(const char *); };
struct P1 { static void PrintValue(SV, int *); };
template <class P, class T> auto call(const T &t) { return P::PrintValue(t, nullptr); }

template <class T, class E, class P, class... Ps> struct F : F<T, E, Ps...> {};
template <class T, class P, class... Ps>
struct F<T, decltype(call<P>(declval<const T &>())), P, Ps...> { using type = P; };
struct P2 { template <class T> static void PrintValue(const T &, int *); };
enum class X { a };
using R = F<X, void, P1, P2>::type;
