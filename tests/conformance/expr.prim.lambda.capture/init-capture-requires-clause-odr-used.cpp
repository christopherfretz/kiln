// [expr.prim.lambda.capture]/6, [temp.constr.decl], [basic.def.odr]: the
// call operator of a generic lambda whose requires-clause names the
// lambda's own init-captures, called at run time, so it gets a symbol.
// The operator's mangled name encodes the requires-clause, and the
// clause names the captures, which belong to the operator. kiln's
// mangler recurses on that without bound and the compile thread
// overflows its stack. clang 19, clang 22 and GCC 16.1 also crash on it.
// Found by the WP-3867 emission differential test, which mangles every
// function in init-capture-pack-requires-clause.cpp; the fix is WP-3926.
//@ expect: run
//@ std: c++23
//@ oracle: none
//@ skip(clang): clang 19 and 22 crash on this (stack overflow in the mangler)
//@ xfail(kiln): WP-3926, the mangler recurses on a requires-clause that names the operator's own init-captures
template <class Fn, class... S> auto mk(Fn fn, S... s) {
  return [fn{fn}, ... s{s}](this auto &&, int a) requires requires { fn(s(a)...); } {
    return fn(s(a)...);
  };
}
auto add = [](auto... v) { return (v + ... + 0); };
int main() { return mk(add, [](int x) { return x; })(1) - 1; }
