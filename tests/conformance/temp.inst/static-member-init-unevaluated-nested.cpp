// [temp.inst]/4, /8 and [expr.const]/21: a name in an unevaluated operand
// is not potentially constant evaluated, whatever encloses the operand (a
// constant-expression, a template argument, a constraint), so the
// initializer of the constexpr variable template specialization or static
// data member it names is not instantiated. Each `bv<N>` fails if its
// initializer is (WP-5599).
//@ expect: compile-ok
//@ std: c++20
template <int N> struct B { static_assert(N < 0); static constexpr int v = 5; };
template <int N> constexpr int bv = B<N>::v;
static_assert(sizeof(bv<1>) == sizeof(int));
static_assert(noexcept(bv<2>));
static_assert(sizeof(decltype(bv<3>)) == sizeof(int));
int a4[sizeof(bv<4>)];
enum E5 { e5 = sizeof(bv<5>) };
struct S6 { int x : sizeof(bv<6>); };
template <int N, int = sizeof(bv<N>)> int f7(int) { return 1; }
int r7 = f7<7>(0);
template <int N> requires(sizeof(bv<N>) > 0) int f8() { return 1; }
int r8 = f8<8>();
template <int N> concept C9 = requires { bv<N>; };
static_assert(C9<9>);
template <int N> decltype(bv<N>) f10() { return 0; }
int r10 = f10<10>();
template <int N> int f11() { return sizeof(bv<N>); }
int r11 = f11<11>();
using t12 = decltype(new int[bv<12>]);

// The static data member forms (reduced from real code).
template <class T> struct A { static const int value; };
template <class T> const int A<T>::value = T::nope;
static_assert(sizeof(A<int>::value) == 4);
template <class T, class = decltype(A<T>::value)> int h(T) { return 0; }
int hh = h(1);
