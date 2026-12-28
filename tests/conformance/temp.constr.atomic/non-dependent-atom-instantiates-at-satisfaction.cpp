// [temp.pre]/9, [temp.concept]/6, [temp.constr.atomic]/3: a constraint is an
// unevaluated operand where it is written, so what a non-dependent atom
// names is not instantiated there, function or variable; deciding its
// satisfaction instantiates it, also where the value does not need it
// (WP-5599).
//@ expect: compile-fail
//@ std: c++20
//@ diag: 16:54 error "static assertion failed due to requirement '11 < 0'"
//@ diag: 16:54 error "static assertion failed due to requirement '12 < 0'"
//@ diag: 16:54 error "static assertion failed due to requirement '13 < 0'"
//@ diag: 17:58 error "static assertion failed due to requirement '14 < 0'"
//@ diag: 19:50 error "static assertion failed due to requirement '15 < 0'"
//@ diag: 16:54 error "static assertion failed due to requirement '16 < 0'"
//@ diag: 16:54 error "static assertion failed due to requirement '17 < 0'"
//@ diag: 17:58 error "static assertion failed due to requirement '18 < 0'"
template <int N> constexpr int bad() { static_assert(N < 0); return 1; }
template <int N> constexpr int badv = [] { static_assert(N < 0); return 1; }();
template <int N> struct Conv {
  constexpr operator int() const { static_assert(N < 0); return 1; }
};
int va(...);

// Never satisfied nor refused: nothing is instantiated.
template <class T> concept N1 = bool(!false || bad<1>());
template <class T> concept N2 = bool(!false || badv<2>);
template <class T> requires (bool(!false || bad<3>())) int n3(T);
template <class T> requires (bool(!false || badv<4>)) int n4(T);
template <class T> int n5(T) requires (bool(!false || Conv<5>{} + 1));

template <class T> concept C1 = bool(!false || bad<11>());
static_assert(C1<int>);
template <class T> concept C2 = bool(!false || bad<12>() == sizeof(T));
static_assert(C2<int>);
template <class T> concept C3 = bool(!false || va(bad<13>));
static_assert(C3<int>);
template <class T> concept C4 = bool(!false || badv<14>);
static_assert(C4<int>);
template <class T> concept C5 = bool(!false || Conv<15>{} + 1);
static_assert(C5<int>);
template <class T> requires (bool(!false || bad<16>())) int r6(T);
int x6 = sizeof(r6(1));
static_assert(requires { requires bool(!false || bad<17>()); });
static_assert(requires { requires bool(!false || badv<18>); });
