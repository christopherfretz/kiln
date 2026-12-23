// [intro.execution]/3-5, [expr.const]/21-22: a constant-expression nested
// in an unevaluated operand is evaluated, so the narrowing check of a
// braced-init-list in it knows the value of a constexpr function
// specialization, as it does that of a variable template's. The same holds
// in a template definition and for a constraint (WP-5599).
//@ expect: compile-ok
//@ std: c++20
template <int N> constexpr int f() { return N; }
template <int N> constexpr int v = N;
template <int> struct TA {};
using P = int *;
enum E { e1 = char{f<1>()}, e2 = char{v<1>} };

decltype(static_cast<int (*)[char{f<1>()}]>(nullptr)) b1;
decltype(static_cast<int (*)[char{v<1>}]>(nullptr)) b2;
decltype(new int[2][char{f<2>()}]) b3;
int b4 = sizeof(int[char{f<3>()}]);
int b5 = alignof(int[char{f<4>()}]);
int b6 = sizeof(static_cast<void (*)(int (&)[char{f<5>()}])>(nullptr));
int b7 = sizeof([](int (&)[char{f<6>()}]) {});
int b8 = sizeof(static_cast<void (*)() noexcept(char{f<7>()} == 7)>(nullptr));
int b9 = sizeof(TA<char{f<8>()}>);
static_assert(noexcept(static_cast<int (*)[char{f<9>()}]>(nullptr)));
static_assert(requires(int (&a)[char{f<10>()}]) { a; });
static_assert(requires { static_cast<int (*)[char{f<11>()}]>(nullptr); });
static_assert(requires { requires char{f<12>()} == 12; });
static_assert(requires { requires char{v<12>} == 12; });

template <class T> concept C1 = char{f<20>()} == 20;
template <class T> concept C2 = char{v<20>} == 20;
template <class T> concept C3 = requires { requires char{f<21>()} == 21; };
static_assert(C1<int> && C2<int> && C3<int>);
template <class T> requires (char{f<22>()} == 22) int r1(T);
template <class T> int r2(T) requires (char{f<23>()} == 23);
int r = sizeof(r1(1)) + sizeof(r2(1));

template <class T> int d() {
  int a[char{f<30>()}];
  static_assert(char{f<31>()} == 31);
  enum { A = char{f<32>()} };
  TA<char{f<33>()}> t;
  if constexpr (char{f<34>()} == 34) return sizeof(int[char{f<35>()}]);
  return sizeof(static_cast<int (*)[char{f<36>()}]>(nullptr)) + sizeof(new int[2][char{f<37>()}]);
}
template <int N> struct Cl {
  int x;
  constexpr Cl(int) : x(N) {}
  constexpr operator int() const { return N; }
  constexpr int operator+(int) const { return N; }
};
template <class T> int dc() {
  int a[char{Cl<40>(1)}], b[char{Cl<41>(1) + 1}], c[char{Cl<42>(1).x}];
  return 1;
}
template <class T> int dn() noexcept(char{f<38>()} == 38);
template <class T> struct D {
  int b : char{f<39>() - 30};
  alignas(char{f<8>()}) char c;
};
