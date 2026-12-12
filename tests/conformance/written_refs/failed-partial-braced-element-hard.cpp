// The hard-error twin of failed-partial-braced-element.cpp: the same
// scoped enumeration to class element initialization in a braced list,
// but inside the body of a function whose return type deduction needs it
// instantiated, outside the immediate context of the partial match
// ([temp.deduct.general]/8, [dcl.spec.auto.general]). Both the nested
// list and the copy-initialized element are diagnosed as errors, as clang
// does, not taken as substitution failures (WP-5119).
//@ std: c++20
//@ expect: compile-fail
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-partial-braced-element-hard.refs
//@ diag: 20:60 error "no matching constructor for initialization of 'SV'"
//@ diag: 23:62 note "in instantiation of function template specialization 'mk<SV, X>' requested here"
//@ diag: 21:61 error "no viable conversion from 'const X' to 'SV'"
//@ diag: 25:63 note "in instantiation of function template specialization 'mk2<SV, X>' requested here"

template <class T> T &&declval();
template <class...> using void_t = void;
struct SV { SV(const char *); };
template <class Ti, class T> auto mk(const T &t) { Ti a[1]{{t}}; return a[0]; }
template <class Ti, class T> auto mk2(const T &t) { Ti a[1]{t}; return a[0]; }
template <class T, class Ti, class = void> struct H { static constexpr int v = 0; };
template <class T, class Ti> struct H<T, Ti, void_t<decltype(mk<Ti>(declval<T>()))>> { static constexpr int v = 1; };
template <class T, class Ti, class = void> struct H2 { static constexpr int v = 0; };
template <class T, class Ti> struct H2<T, Ti, void_t<decltype(mk2<Ti>(declval<T>()))>> { static constexpr int v = 1; };
enum class X { a };
int h = H<X, SV>::v;
int h2 = H2<X, SV>::v;
