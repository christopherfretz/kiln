// Hard-error twins of the nested shapes of failed-partial-braced-element.cpp:
// a braced list checked by an instantiation an element of another list
// needs. QH's constructor needs B1<T, SV> matched (by an enable_if-style
// default template argument, not a constraint, the same at clang 19 and
// 22); that list fails in the immediate context, so the constructor is not
// viable and the outer lists, not in a SFINAE context, are errors with
// clang's diagnostics; h2's excess element is not reported, as its list
// already failed. HB's static data member initializer is a list failing
// outside any SFINAE context: it is diagnosed, the default template
// argument that instantiates it fails, and the outer lists' elements find
// no viable constructor, as clang reports ([temp.deduct.general]/8; WP-5119).
//@ std: c++20
//@ expect: compile-fail
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-partial-braced-element-nested-hard.refs
//@ diag: 35:13 error "no viable conversion from 'H1' to 'QH'"
//@ diag: 36:14 error "no viable conversion from 'H2' to 'QH'"
//@ diag: 37:13 error "no viable conversion from 'H3' to 'SV'"
//@ diag: 39:7 error "no viable conversion from 'H1' to 'QH'"
//@ diag: 40:81 error "no viable conversion from 'H4' to 'SV'"
//@ diag: 41:45 note "in instantiation of static data member 'HB<H4>::v' requested here"
//@ diag: 43:13 error "no viable conversion from 'H4' to 'QI'"
//@ diag: 44:14 error "no viable conversion from 'H4' to 'QI'"

template <class T> T &&declval();
template <class...> using void_t = void;
template <class T> using Arr = T[];
struct SV { SV(const char *); };
template <class T, class Ti, class = void> struct B1 { static constexpr int v = 0; };
template <class T, class Ti> struct B1<T, Ti, void_t<decltype(Arr<Ti>{{declval<T>()}})>> { static constexpr int v = 1; };
template <bool> struct En {};
template <> struct En<true> { using type = int; };
struct QH { template <class T, int V = B1<T, SV>::v, class = typename En<V == 1>::type> QH(T); };
enum class H1 { a }; enum class H2 { a }; enum class H3 { a };
QH h1[] = { H1::a };
QH h2[1] = { H2::a, H2::a };
SV h3[] = { H3::a, "x" };
struct SQ { QH m; int n; };
SQ h4{H1::a, 1, 2};
template <class T> struct HB { static constexpr int v = sizeof(decltype(Arr<SV>{T::a})); };
struct QI { template <class T, int = HB<T>::v> QI(T); };
enum class H4 { a };
QI qi[] = { H4::a };
QI qj[1] = { H4::a, H4::a };
