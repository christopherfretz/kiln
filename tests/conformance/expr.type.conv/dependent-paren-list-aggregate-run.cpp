// [expr.type.conv]/2, [dcl.init.general]/16.6.2.2 (P0960, WP-3724): a
// dependent `T(a, b)` instantiating to parenthesized aggregate initialization
// (`CXXParenListInitExpr`) runs with the expected field values across direct,
// single-arg, pack, braced, and nested-template instantiations.
//@ expect: run
struct A { int x, y; };
template <class T> T make(int a, int b) { return T(a, b); }
template <class T> T make1(int a) { return T(a); }
template <class T> T make_brace(int a, int b) { return T{a, b}; }
template <class T, class... As> T make_pack(As... as) { return T(as...); }
template <class U> struct Outer {
  template <class T> static T make(U a, int b) { return T(a, b); }
};
int main() {
  if (make<A>(1, 2).y - 2 != 0) return 1;
  if (make<A>(1, 2).x != 1) return 2;
  if (make1<A>(5).x != 5 || make1<A>(5).y != 0) return 3;
  if (make_brace<A>(6, 7).x != 6 || make_brace<A>(6, 7).y != 7) return 4;
  if (make_pack<A>(3, 4).x != 3 || make_pack<A>(3, 4).y != 4) return 5;
  if (Outer<int>::make<A>(8, 9).x != 8 || Outer<int>::make<A>(8, 9).y != 9) return 6;
  return 0;
}
