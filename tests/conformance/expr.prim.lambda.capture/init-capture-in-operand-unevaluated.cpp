// [intro.execution]/3, [expr.prim.lambda.capture]/7: the initializer of an
// init-capture is a subexpression of its lambda-expression, so in an unevaluated
// operand it is not evaluated: it instantiates no function or variable that is
// not needed for a type, and the enclosing lambda does not capture what it
// names. clang evaluates it as it is parsed. GCC 13, 14 and 16.1 agree (WP-5599).
//@ expect: compile-ok
//@ std: c++20
//@ skip(clang): clang evaluates the initializer as it is parsed
template<class T, int N> int v = T::none;
template<class T, int N> constexpr int c() { return T::none; }
template<class T, int N> int f() { return T::none; }
void function() {
    int x = 1;
    static_assert(sizeof([n = v<int, 1>] { return n; }()) == sizeof(int));
    static_assert(sizeof([n = f<int, 2>()] { return n; }()) == sizeof(int));
    static_assert(noexcept(sizeof([n = c<int, 3>()] { return n; }())));
    decltype([n = f<int, 4>()] { return n; }()) y = x;
    // 4 bytes with clang 19 and 22, which capture x: an ABI difference
    // (docs/status/deviations.md).
    auto l = [=] { return sizeof([n = x] { return n; }()); };
    static_assert(sizeof(l) == 1);
    (void)y;
}
