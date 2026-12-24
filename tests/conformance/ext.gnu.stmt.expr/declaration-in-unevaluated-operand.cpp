// [intro.execution]/5, [expr.const]/21: the initializer of a declaration in a
// statement expression, a default argument, a default member initializer and an
// init-capture are full-expressions of their own, evaluated also where the
// declaration is in an unevaluated operand, so what they name is instantiated
// (clang's `ActOnCXXEnterDeclInitializer`; WP-5599).
//@ expect: compile-ok
//@ std: c++20
//@ args: -Wno-gnu-statement-expression
template<class T, int N> constexpr int v = 4;
template<class T, int N> struct A {
    static constexpr int i = 4;
    static const int o;
};
template<class T, int N> const int A<T, N>::o = 4;
template<class T, int N> constexpr int f() { return 4; }

void function() {
    char a1[sizeof(({ constexpr int n = v<int, 1>; char c[n]; c; }))];
    char a2[sizeof(({ constexpr int n(A<int, 1>::i); n; }))];
    char a3[sizeof(({ const int n{A<int, 1>::o}; char c[n]; c; }))];
    char a4[sizeof(({ static constexpr int n = f<int, 1>(); n; }))];
    decltype(({ constexpr auto n = v<int, 2>; n; })) a5 = 0;
    bool a6 = noexcept(({ constexpr int m = 1, n = v<int, 3>; m + n; }));
    int a7 = sizeof(({ int r = 0; if constexpr (constexpr int n = v<int, 4>; n == 4) r = 1; r; }));
    int a8 = sizeof(({ struct Z { int z = v<int, 5>; }; constexpr Z z{}; char c[z.z]; c[0]; }));
    int a9 = sizeof(({ constexpr auto g = [](int x = v<int, 6>) { return x; }; char c[g()]; c[0]; }));
    int a10 = sizeof(({ constexpr auto g = [n = v<int, 7>] { return n; }; char c[g()]; c[0]; }));
    (void)a1, (void)a2, (void)a3, (void)a4, (void)a5, (void)a6, (void)a7, (void)a8, (void)a9, (void)a10;
}

template<class T> int not_instantiated() {
    static_assert(sizeof(({ constexpr int n = v<int, 11>; n; })) == sizeof(int));
    int a[sizeof(({ constexpr int n = A<int, 11>::i; char c[n]; c[0]; }))];
    return sizeof(({ constexpr int n = A<int, 11>::o; char c[n]; c[0]; })) + sizeof(a);
}

template<class T> int instantiated() {
    static_assert(sizeof(({ constexpr int n = v<int, 21>; n; })) == sizeof(int));
    static_assert(sizeof(({ constexpr int n = v<T, 22>; n; })) == sizeof(int));
    static_assert(requires { requires sizeof(({ constexpr int n = A<T, 22>::i; n; })) == sizeof(int); });
    int a[sizeof(({ struct Z { int z = v<T, 23>; }; constexpr Z z{}; char c[z.z]; c[0]; }))];
    int b[sizeof(({ constexpr auto g = [](int x = v<T, 24>) { return x; }; char c[g()]; c[0]; }))];
    int c[sizeof(({ constexpr auto g = [n = v<T, 25>] { return n; }; char c[g()]; c[0]; }))];
    return sizeof(a) + sizeof(b) + sizeof(c);
}
int r = instantiated<int>();
