// The operand of `^^` in the written-reference table (WP-5560,
// spec/ast.md §18.4.1): its last name has the entry the same name has
// without `^^` in the same scope, with the same routes. The control
// stands on the line below its operands. A bare namespace is `nns`, a
// template `template`, a concept `concept`; `^^ft` holds the template, so
// its entry has no `found=`; `^^::` writes no name.
//@ written-refs: reflect-operand.refs
//@ std: c++26
//@ args: -freflection -Wno-undefined-internal
//@ skip(clang): clang does not implement P2996 reflection
using info = decltype(^^int);
struct S {
  int a; static int s; int g(); struct M { }; enum { me }; int b : 3;
  template <class U> int mt();
  template <class U> struct MC { };
  int operator()(int);
  operator int() const;
  ~S();
  union { int u; };
};
int f(); extern int v; enum { e }; enum class E { e1 };
template <class T> int ft();
template <class T> struct CT { static int s; };
template <class T> using AT = CT<T>;
template <class T> constexpr int vt = 1;
template <class T> concept C = true;
template <template <class> class> struct X;
int operator+(S, S); int operator""_x(unsigned long long);
namespace q {
  namespace n { int x(); } namespace na = n;
  int f(); template <class T> struct CT { }; template <class T> concept C = true;
}
namespace d { int df(); inline namespace i { int di(); } }

constexpr info r1 = ^^f, r2 = ^^q::f, r3 = ^^::f, r4 = ^^v, r5 = ^^e, r6 = ^^E::e1;
auto *c1 = &f, *c2 = &q::f, *c3 = &::f; int *c4 = &v; constexpr int c5 = e; constexpr E c6 = E::e1;

constexpr info m1 = ^^S::a, m2 = ^^S::s, m3 = ^^S::g, m4 = ^^S::me, m5 = ^^S::u, m6 = ^^S::b;
constexpr auto n1 = &S::a, n5 = &S::u; auto n2 = &S::s; auto n3 = &S::g; int n4 = S::me;

constexpr info t1 = ^^S, t2 = ^^S::M, t3 = ^^CT<int>, t4 = ^^AT<int>, t5 = ^^const S *;
S *u1; S::M *u2; CT<int> *u3; AT<int> *u4; const S *u5;

constexpr info p1 = ^^CT, p2 = ^^q::CT, p3 = ^^AT, p4 = ^^S::MC, p5 = ^^ft, p6 = ^^ft<int>, p7 = ^^vt, p8 = ^^vt<int>;
X<CT> *w1; X<q::CT> *w2; X<AT> *w3; X<S::MC> *w4; auto *w6 = &ft<int>; int w8 = vt<int>;

constexpr info k1 = ^^C, k2 = ^^q::C;
constexpr bool l1 = C<int>, l2 = q::C<int>;

constexpr info o1 = ^^operator+, o2 = ^^S::operator(), o3 = ^^S::operator int, o4 = ^^operator""_x, o5 = ^^S::~S;
auto *i1 = &operator+; auto i2 = &S::operator(); auto i3 = &S::operator int; auto *i4 = &operator""_x;

constexpr info a1 = ^^q, a2 = ^^q::n, a3 = ^^q::na, a4 = ^^::q, a5 = ^^::;
int b1 = q::f(), b2 = q::n::x(), b3 = q::na::x(), b4 = ::q::f();

using namespace d;
constexpr info j1 = ^^df, j2 = ^^di, j3 = ^^d::di;
auto *z1 = &df, *z2 = &di, *z3 = &d::di;

// A function hides a namespace from `^^`, and not from a qualifier.
namespace h {
  int n(int); namespace deep { int y(); }
  constexpr info g1 = ^^n, g2 = ^^deep;
}
namespace h2 { using namespace q; int n(int); constexpr info g1 = ^^n; int g2 = n::x(); }

// Local names, macros, a computed qualifier.
#define REFL ^^
#define NAME f
#define WHOLE ^^q::f
int local(int p) {
  static int l; extern int be; int lf(int);
  constexpr info x1 = ^^p, x2 = ^^l, x3 = ^^be, x4 = ^^lf;
  return sizeof(p) + sizeof(l) + sizeof(be) + lf(1);
}
constexpr info y1 = REFL f, y2 = ^^NAME, y3 = WHOLE;
constexpr info y5 = ^^[: ^^q::n :]::x;

// Annotations.
struct [[=^^f]] A1 { [[=^^S::a]] int m; };
[[=^^q]] void a6([[=^^f]] int p);
