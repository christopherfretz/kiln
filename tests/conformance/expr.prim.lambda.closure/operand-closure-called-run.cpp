// [expr.prim.lambda.closure], [dcl.fct.default]/9, [basic.def.odr]/4: a closure
// whose lambda-expression is in an unevaluated operand can be called outside
// it, so what its body, its default arguments and the declarations in its body
// name is instantiated and emitted for that call. clang 22 agrees (WP-5599).
//@ expect: run
//@ std: c++20
//@ stdout: 1 4 3 8 16 22 28 24 11 13 32
//@ skip(gcc): GCC rejects a class definition in a decltype operand
extern "C" int printf(const char *, ...);
template<class T, int N> int v = N;
template<class T, int N> int f() { return N; }
template<class U> int body() { decltype([] { return v<int, 1>; }) l; return l(); }
template<class U> int variable() { decltype([] { int n = v<int, 2>; return n + f<int, 2>(); }) l; return l(); }
template<class U> int argument() { decltype([](int x = v<int, 3>) { return x; }) l; return l(); }
int argument_outside() { decltype([](int x = v<int, 4> + f<int, 4>()) { return x; }) l; return l(); }
int nested() {
    decltype([] {
        auto g = [](int x = v<int, 5> + f<int, 5>()) { return x; };
        struct Z { int z = v<int, 6>; };
        return g() + Z{}.z;
    }) l;
    return l();
}
template<class U> int nested_in_template() {
    decltype([] {
        auto g = [](int x = v<int, 7> + f<int, 7>()) { return x; };
        struct Z { int z = v<int, 8>; };
        return g() + Z{}.z;
    }) l;
    return l();
}
template<class U> int nested_dependent() {
    decltype([] {
        auto g = [](U x = v<U, 9> + f<U, 9>()) { return x; };
        struct Z { U z = v<U, 10>; };
        return g() + Z{}.z;
    }) l;
    return l();
}
template<class U> int statement() {
    return decltype(({ auto q = [] { return v<int, 12> + f<int, 12>(); }; q; })){}();
}
template<class T> auto w = [] { return v<int, 11>; };
template<class U> int variable_template() { return decltype(w<U>){}(); }
template<class U> int argument_dependent() { decltype([](U x = v<U, 13>) { return x; }) l; return l(); }
template<class U> int argument_function() { decltype([](U x = f<U, 15>() + f<int, 17>()) { return x; }) l; return l(); }
int main() {
    printf("%d %d %d %d %d %d %d %d %d %d %d\n", body<int>(), variable<int>(), argument<int>(), argument_outside(),
        nested(), nested_in_template<int>(), nested_dependent<int>(), statement<int>(), variable_template<int>(),
        argument_dependent<int>(), argument_function<int>());
}
