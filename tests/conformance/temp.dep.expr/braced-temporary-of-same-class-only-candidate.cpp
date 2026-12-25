// [temp.deduct.call]/1, [expr.type.conv]/2: `Y{y}` in a template has the
// type `Y`, so `D` is deduced from it when the call is instantiated; no
// other candidate is needed (WP-5987: at -fclang-compat=19 this was "no
// matching function", the argument was the bare list `{y}`). Matches clang
// 19 and 22.
//@ expect: compile-ok
//@ strict-diags
struct Y { Y() = default; Y(int); };
template <class T, class D> T f(const D &) { return T{}; }
template <class T> int g(T) { Y y{}; return f<T>(Y{y}); }
int h() { return g(0); }
