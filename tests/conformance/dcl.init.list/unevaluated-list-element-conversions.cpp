// [dcl.init.list]/3, [expr.const]/21-22: what a braced-init-list in an
// unevaluated operand names or calls to initialize a vector, a complex or a
// scalar, through an object, a pointer to member, a discarded operand or a
// defaulted comparison, is needed for constant evaluation (WP-5599).
//@ expect: compile-fail
//@ std: c++20
//@ diag: 23:76 error "static assertion failed due to requirement '1 < 0'"
//@ diag: 23:76 error "static assertion failed due to requirement '2 < 0'"
//@ diag: 23:76 error "static assertion failed due to requirement '3 < 0'"
//@ diag: 23:76 error "static assertion failed due to requirement '4 < 0'"
//@ diag: 32:56 error "static assertion failed due to requirement 'sizeof(int) == 99'"
//@ diag: 25:44 error "static assertion failed due to requirement '5 < 0'"
//@ diag: 26:37 error "static assertion failed due to requirement '6 < 0'"
//@ diag: 22:54 error "static assertion failed due to requirement '7 < 0'"
//@ diag: 22:54 error "static assertion failed due to requirement '8 < 0'"
//@ diag: 22:54 error "static assertion failed due to requirement '9 < 0'"
//@ diag: 22:54 error "static assertion failed due to requirement '10 < 0'"
//@ diag: 43:14 error "attempt to use a deleted function"
//@ diag: 46:19 error "static assertion failed due to requirement 'sizeof(Q<int>) == 98'"
//@ diag: 53:44 error "static assertion failed due to requirement '13 < 0'"
//@ diag: 57:43 error "static assertion failed due to requirement '14 < 0'"
template <int N> constexpr int bad() { static_assert(N < 0); return 1; }
template <int N> struct C { constexpr operator int() const { static_assert(N < 0); return 5; } };
template <int N> struct Mt {
  static constexpr int s() { static_assert(N < 0); return 1; }
  constexpr int m() { static_assert(N < 0); return 1; }
};
typedef float VF __attribute__((vector_size(8)));
decltype(VF{C<1>{}, C<2>{}}) *p1;
int p3() { return sizeof((_Complex double){C<3>{}, C<4>{}}); }
using P = int (*)(int);
template <class T> constexpr int ov(T) { static_assert(sizeof(T) == 99); return 1; }
decltype(P{&ov}) *p4;
Mt<5> mm;
decltype(int{mm.s()}) *p5;
decltype(int{(&Mt<6>::m) != nullptr}) *p6;
decltype(int{(bad<7>, 1)}) *p7;
decltype(int{+bad<8> != nullptr}) *p8;
decltype(int{!bad<9>}) *p9;
decltype(int{true ? bad<10> != nullptr : 0}) *p10;
struct DD { constexpr DD() {} constexpr ~DD() = delete; constexpr operator int() const { return 5; } };
DD dd();
decltype(int{dd()}) *p11;
template <class T> struct Q {
  template <class U> friend constexpr bool operator==(const Q &, const U &) {
    static_assert(sizeof(U) == 98); return true;
  }
};
struct Cm { Q<int> q; constexpr bool operator==(const Cm &) const noexcept = default; };
decltype(int{(&Cm::operator==) != nullptr}) *p12;
// A default template argument that is a function's address is a constant
// expression of its own, evaluated whatever encloses its use.
template <int N> void nd() { static_assert(N < 0); }
template <class T, void (*F)() = nd<13>> struct X {};
int p13 = sizeof(X<int>);
// So is a noexcept-specifier, read from an unevaluated operand.
template <int N> int nf() { static_assert(N < 0); return 1; }
template <class T> void fn() noexcept(1 || nf<14>());
int p14 = sizeof(noexcept(fn<int>()));
