// WP-5133 odr-use matrix, M25 (used twin): a block-scope variable of a template named in a template argument or an array bound.
// Spec: spec/ast.md §29.6.5 (D3). A substituted address witnesses its concrete referent. Declared-from edges roll witnesses up to the pattern.
// The clang19/ twin shares this golden.
//@ odr-uses: ../m25-local-placements-used.odr
//@ args: -fclang-compat=19 -w
//@ std: c++26
template<int*> struct X {};
template<const int*> struct XC {};
template<const int&> struct XR {};
template<int> struct XI {};
struct S { int m; };
template<auto> struct Z {};
template<class T> int a1() { static int s; X<&s> x; return 0; }
int u1 = a1<int>();
template<class T> int a2() { { static int s; { X<&s> x; } } return 0; }
int u2 = a2<int>();
template<class T> int a3() { for (int i = 0; i < 1; ++i) { static int s; X<&s> x; } return 0; }
int u3 = a3<int>();
template<class T> int a4() { if (static int s = 0; true) { X<&s> x; } return 0; }
int u4 = a4<int>();
template<class T> int a5() { static int s; struct L { int m() { X<&s> x; return 0; } }; return L().m(); }
int u5 = a5<int>();
template<class T> int a6() { struct L { int m() { static int s; X<&s> x; return 0; } }; return L().m(); }
int u6 = a6<int>();
template<class T> int a7() { static const int s = 3; XR<s> x; XC<&s> y; return 0; }
int u7 = a7<int>();
template<class T> int a8() { static S s; X<&s.m> x; return 0; }
int u8 = a8<int>();
template<class T> int a9() { static int s[2]; X<&s[1]> x; X<s> y; return 0; }
int u9 = a9<int>();
template<class T> int a11() { static int s; static constexpr int* p = &s; X<p> x; return 0; }
int u11 = a11<int>();
template<class T> int a12() { static int s; static int& r = s; X<&r> x; return 0; }
int u12 = a12<int>();
template<class T> int a13() { static int s; constexpr int* p = &s; X<p> x; return 0; }
int u13 = a13<int>();
template<class T> int a14() { try { throw 1; } catch (int e) { static int s; X<&s> x; } return 0; }
int u14 = a14<int>();
template<class T> int a16() { static int s; return [](auto) { return [](auto) { X<&s> x; return 0; }(1); }(1); }
int u16 = a16<int>();
template<class T> int a17() { return [](auto) { static int s; return [](auto) { X<&s> x; return 0; }(1); }(1); }
int u17 = a17<int>();
template<class T> struct A18 {
  A18() { static int s; X<&s> x; }
  ~A18() { static int s; X<&s> x; }
  template<class U> int m() { static int s; X<&s> x; return 0; }
  static int sm() { static int s; X<&s> x; return 0; }
  friend int fr(A18) { static int s; X<&s> x; return 0; }
  operator int() { static int s; X<&s> x; return 0; }
};
int u18 = A18<int>().m<long>() + A18<int>::sm() + fr(A18<int>()) + int(A18<int>());
template<class T> int v19 = [] { static int s; X<&s> x; return 0; }();
int u19 = v19<int>;
template<class T> struct A20 { int nsdmi = [] { static int s; X<&s> x; return 0; }(); };
int u20 = A20<int>().nsdmi;
template<class T> int a21(int p = [] { static int s; X<&s> x; return 0; }()) { return p; }
int u21 = a21<int>();
template<class T> int a22() { static int s; using A = X<&s>; A x; typedef X<&s> B; B y; return 0; }
int u22 = a22<int>();
template<class T> int a23() { static int s; return sizeof(X<&s>) + alignof(X<&s>); }
int u23 = a23<int>();
template<class T> int a24() { static int s; auto l = [](X<&s>) { return 0; }; return l({}); }
int u24 = a24<int>();
template<class T> int a26() { static int s; delete new X<&s>; (void)static_cast<X<&s>*>(nullptr); return 0; }
int u26 = a26<int>();
template<class T> int a27() { static int s; struct L { X<&s> m; }; L l; (void)l; return 0; }
int u27 = a27<int>();
template<class T> int a28() { static int s; return Z<&s>{}, 0; }
int u28 = a28<int>();
template<class T> int a29() { static int s; static int t; int arr[&s != &t ? 2 : 1]; return sizeof arr; }
int u29 = a29<int>();
template<class T> int a31() { static int s; enum E { e = &s != nullptr ? 1 : 2 }; return e; }
int u31 = a31<int>();
template<class T> int a32() { static int s; static_assert(&s != nullptr); return 0; }
int u32 = a32<int>();
template<class T> int a33() { static int s; struct L { int bf : (&s != nullptr ? 3 : 4); }; return sizeof(L); }
int u33 = a33<int>();
template<class T> int a34() { static int s; alignas(&s != nullptr ? 8 : 16) int al = 0; return al; }
int u34 = a34<int>();
template<class T> int a36() { static int s; switch (0) { case (&s != nullptr ? 0 : 1): break; } return 0; }
int u36 = a36<int>();
template<class T> int a37() { static int s; auto l = []<int* P = &s>() { return P; }; return l() != nullptr; }
int u37 = a37<int>();
template<class T> int a39() { static int s; if constexpr (&s != nullptr) { return 1; } return 0; }
int u39 = a39<int>();
template<class T> int a41() { static int s; X<&s> x[2]; return 0; }
int u41 = a41<int>();
template<class T> auto a42() { static int s; return X<&s>{}; }
auto u42 = a42<int>();
template<class T> int a43() { static int s; template for (auto v : {1, 2}) { static int t; X<&t> x; X<&s> y; } return 0; }
int u43 = a43<int>();

// The reads in a11 and a13 do not odr-use p. This reference argument binds p.
template<int *const &> struct XPR {};
template<class T> int a44() { static int s; static constexpr int *p = &s; XPR<p> x; return 0; }
int u44 = a44<int>();

// Trial conversion for the losing overload reads p. The selected overload binds it.
template<int *, int &> void pick_pointer(float) {}
template<int *const &Pointer, int &> void pick_pointer(int) {
  if (!Pointer) __builtin_trap();
}
template<class T> void a45() {
  static int s, t;
  static constexpr int *p = &s;
  pick_pointer<p, t>(0);
}
template void a45<int>();
