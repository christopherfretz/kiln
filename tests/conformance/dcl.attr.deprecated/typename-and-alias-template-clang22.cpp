// [dcl.attr.deprecated]/4, [temp.alias] (WP-4855): non-dependent deprecated
// types inside an alias template definition do not warn (clang's template-head
// delayed diagnostics are discarded for alias templates; instantiation of a
// dependent deprecated type still warns); outside alias templates, clang 22
// warns on both non-dependent `typename S::X` and `S::X`
// (typename-and-alias-template.cpp covers clang 19).
//@ expect: compile-ok
//@ strict-diags
//@ requires: clang>=22
//@ args: -std=c++23
//@ diag: 93:19 warning "'P<int>' is deprecated: dep P"
//@ diag: 98:3 note "in instantiation of template type alias 'DepP' requested here"
//@ diag: 72:28 note "'P<int>' has been explicitly marked deprecated here"
//@ diag: 106:15 warning "'X' is deprecated: dep X"
//@ diag: 67:13 note "'X' has been explicitly marked deprecated here"
//@ diag: 107:6 warning "'X' is deprecated: dep X"
//@ diag: 67:13 note "'X' has been explicitly marked deprecated here"
//@ diag: 108:26 warning "'X' is deprecated: dep X"
//@ diag: 67:13 note "'X' has been explicitly marked deprecated here"
//@ diag: 109:17 warning "'X' is deprecated: dep X"
//@ diag: 67:13 note "'X' has been explicitly marked deprecated here"
//@ diag: 110:24 warning "'X' is deprecated: dep X"
//@ diag: 67:13 note "'X' has been explicitly marked deprecated here"
//@ diag: 111:15 warning "'X' is deprecated: dep X"
//@ diag: 67:13 note "'X' has been explicitly marked deprecated here"
//@ diag: 114:15 warning "'X' is deprecated: dep X"
//@ diag: 67:13 note "'X' has been explicitly marked deprecated here"
//@ diag: 115:6 warning "'X' is deprecated: dep X"
//@ diag: 67:13 note "'X' has been explicitly marked deprecated here"
//@ diag: 120:39 warning "'X' is deprecated: dep X"
//@ diag: 67:13 note "'X' has been explicitly marked deprecated here"
//@ diag: 120:45 warning "'X' is deprecated: dep X"
//@ diag: 67:13 note "'X' has been explicitly marked deprecated here"
//@ diag: 121:15 warning "'X' is deprecated: dep X"
//@ diag: 67:13 note "'X' has been explicitly marked deprecated here"
//@ diag: 122:6 warning "'X' is deprecated: dep X"
//@ diag: 67:13 note "'X' has been explicitly marked deprecated here"
//@ diag: 125:39 warning "'X' is deprecated: dep X"
//@ diag: 67:13 note "'X' has been explicitly marked deprecated here"
//@ diag: 125:45 warning "'X' is deprecated: dep X"
//@ diag: 67:13 note "'X' has been explicitly marked deprecated here"
//@ diag: 126:15 warning "'X' is deprecated: dep X"
//@ diag: 67:13 note "'X' has been explicitly marked deprecated here"
//@ diag: 127:6 warning "'X' is deprecated: dep X"
//@ diag: 67:13 note "'X' has been explicitly marked deprecated here"
//@ diag: 133:31 warning "'X' is deprecated: dep X"
//@ diag: 67:13 note "'X' has been explicitly marked deprecated here"
//@ diag: 134:22 warning "'X' is deprecated: dep X"
//@ diag: 67:13 note "'X' has been explicitly marked deprecated here"
//@ diag: 138:25 warning "'X' is deprecated: dep X"
//@ diag: 67:13 note "'X' has been explicitly marked deprecated here"
//@ diag: 139:16 warning "'X' is deprecated: dep X"
//@ diag: 67:13 note "'X' has been explicitly marked deprecated here"
//@ diag: 141:15 warning "'X' is deprecated: dep X"
//@ diag: 67:13 note "'X' has been explicitly marked deprecated here"
//@ diag: 142:6 warning "'X' is deprecated: dep X"
//@ diag: 67:13 note "'X' has been explicitly marked deprecated here"
//@ diag: 144:17 warning "'X' is deprecated: dep X"
//@ diag: 67:13 note "'X' has been explicitly marked deprecated here"
//@ diag: 145:8 warning "'X' is deprecated: dep X"
//@ diag: 67:13 note "'X' has been explicitly marked deprecated here"
//@ diag: 146:23 warning "'X' is deprecated: dep X"
//@ diag: 67:13 note "'X' has been explicitly marked deprecated here"
//@ diag: 147:14 warning "'X' is deprecated: dep X"
//@ diag: 67:13 note "'X' has been explicitly marked deprecated here"
struct S {
  using X [[deprecated("dep X")]] = int;
  struct [[deprecated("dep Y")]] Y {};
  [[deprecated("dep val")]] static constexpr int val = 1;
};
using GlobalX [[deprecated("dep GX")]] = int;
template<class T> struct [[deprecated("dep P")]] P {};
template<class T> struct Box {};

// Alias template definitions (file, member, template member, default arg, requires):
// all non-dependent uses stay silent (both uninstantiated and instantiated).
template<class T> using A1 = typename S::X;
template<class T> using A2 = S::X;
template<class T> using A3 = typename S::Y;
template<class T> using A4 = S::Y;
template<class T> using A5 = GlobalX;
template<class T = S::X> using A6 = T;
template<class T> requires (S::val > 0) using A7 = T;
struct MemberHost {
  template<class T> using MA1 = typename S::X;
  template<class T> using MA2 = S::X;
};
template<class U> struct TemplHost {
  template<class T> using TMA1 = typename S::X;
  template<class T> using TMA2 = S::X;
};
// Dependent deprecated template in an alias template still warns on instantiation.
template<class T> using DepP = P<T>;
void inst_aliases() {
  A1<int> a1;
  A2<int> a2;
  A5<int> a5;
  DepP<int> dp;
  MemberHost::MA1<int> ma1;
  TemplHost<int>::TMA2<int> tma2;
  (void)a1; (void)a2; (void)a5; (void)dp; (void)ma1; (void)tma2;
}

// Class templates (uninstantiated and instantiated).
template<class T> struct B1 {
  typename S::X m1;
  S::X m2;
  using U1 = typename S::X;
  using U2 = S::X;
  void mf1(typename S::X);
  void mf2(S::X);
};
template<class T> struct B2 {
  typename S::X m1;
  S::X m2;
};
B2<int> b2;

// Function templates (uninstantiated and instantiated).
template<class T> void f1(typename S::X, S::X) {
  typename S::X l1;
  S::X l2;
  (void)l1; (void)l2;
}
template<class T> void f2(typename S::X, S::X) {
  typename S::X l1;
  S::X l2;
  (void)l1; (void)l2;
}
void call_f2() { f2<int>(0, 0); }

// Variable templates (uninstantiated and instantiated).
template<class T> typename S::X vt1 = 0;
template<class T> S::X vt2 = 0;
int use_vt() { return vt1<int> + vt2<int>; }

// Non-templates.
using NT1 = typename S::X;
using NT2 = S::X;
struct NTS {
  typename S::X m1;
  S::X m2;
};
Box<typename S::X> bx1;
Box<S::X> bx2;
int fc1 = typename S::X(0);
int fc2 = S::X(0);
