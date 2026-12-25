//@ expect: ast
//@ ast-filter: f
// [expr.type.conv]/2: `Y{y}` of the non-aggregate class `Y` itself is a
// CXXTemporaryObjectExpr with `list` at every compatibility level (WP-5987:
// at -fclang-compat=19 it was a CXXConstructExpr, which the instantiation
// of a template read as the bare list `{y}`). A variable's `{y}` is a
// CXXConstructExpr. Matches clang 19 and 22.
struct Y { Y(); Y(int); };
struct D : Y {};
void take(const Y&);
void f(Y y, D d) {
  take(Y{y});
  take(Y{static_cast<Y&&>(y)});
  take(Y{d});
  take(Y(y));
  Y v{y};
}
template <class T> void ft(T, Y y) { take(Y{y}); }
