// [expr.const]/21, [temp.constr.atomic]/3, [class.default.ctor]/4,
// [class.inhctor.init]: deciding a constraint defines the implicitly-defined
// constructors its temporaries need, in a requirement that is decided where it
// is written and in the part without a template parameter of a dependent one
// (WP-5599).
//@ expect: compile-ok
//@ std: c++20
struct Df { int x = 1; constexpr Df() = default; };
struct Ba { int x; constexpr Ba(int) : x(1) {} };
struct Ih : Ba { using Ba::Ba; };
struct Cv { Df d; constexpr operator int() const { return d.x; } };

// Decided where it is written.
bool b1 = requires { requires Df().x == 1; };
bool b2 = requires { requires Df{}.x == 1; };
bool b3 = requires { requires Ih(1).x == 1; };
bool b4 = requires { requires Cv() == 1; };
static_assert(requires { requires Df().x == 1 && Ih(1).x == 1; });
template <class T> bool f() { return requires { requires Df().x == 1 && Ih(1).x == 1; }; }
bool b5 = f<int>();

// The part without a template parameter of a dependent constraint. Nothing
// before the constraint defines the constructor it needs.
struct Ih1 : Ba { using Ba::Ba; };
template <class T> concept C1 = requires { requires sizeof(T) * Ih1(1).x > 0; };
bool c1 = C1<int>;
struct Df2 { int x = 1; constexpr Df2() = default; };
template <class T> concept C2 = sizeof(T) * Df2().x > 0;
bool c2 = C2<int>;
struct Df3 { int x = 1; constexpr Df3() = default; };
struct Cv3 { Df3 d; constexpr operator int() const { return d.x; } };
template <class T> requires (sizeof(T) * Cv3() > 0) constexpr int g(T) { return 1; }
int c3 = g(0);
struct Ih4 : Ba { using Ba::Ba; };
template <class T> struct S { int m() requires (sizeof(T) + Ih4(1).x > 1) { return 1; } };
int c4 = S<int>().m();
static_assert(C1<char> && C2<char> && g('c') == 1);
