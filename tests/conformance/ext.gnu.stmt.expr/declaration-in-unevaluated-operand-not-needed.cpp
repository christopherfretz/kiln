// [temp.res.general]/6, [dcl.fct.default], [temp.inst]/4: a declaration in an
// unevaluated operand instantiates no more than one anywhere else: a template
// definition does not odr-use the variables it names, and a default argument
// or default member initializer that is not used needs only its constants. An
// array bound there is a constant-expression all the same: four<int> is
// instantiated (WP-5599).
//@ expect: compile-ok
//@ std: c++20
//@ args: -Wno-gnu-statement-expression
template<class T> int v = T::none;
template<class T> int f() { return T::none; }
template<class T> struct A { static int i; };
template<class T> int A<T>::i = T::none;
template<class T> constexpr int four() { return 4; }

template<class T> void never() {
    int a1[sizeof(({ int n = v<int>; n; }))];
    int a2[sizeof(({ int n{A<int>::i}; n; }))];
    int a3[sizeof(({ static int n = f<int>(); n; }))];
    int a4[sizeof(({ auto g = [n = v<int>] { return n; }; g(); }))];
    int a5[sizeof(({ int n = 0; for (int k = v<int>; k;) ++n; n; }))];
    static_assert(noexcept(({ const int &n = v<int>; n; })));
    int a6[sizeof(({ int a[v<int>]; a[0]; }))];
    int a7[sizeof(({ int a[A<int>::i]; a[0]; }))];
    int a8[sizeof(({ int a[char{four<int>()}]; a[0]; }))];
    (void)a1, (void)a2, (void)a3, (void)a4, (void)a5, (void)a6, (void)a7, (void)a8;
}

void function() {
    int a1 = sizeof(({ int g(int x = v<int>); 0; }));
    int a2 = sizeof(({ int h(int x = f<int>()); 0; }));
    int a3 = sizeof(({ auto g = [](int x = v<int>) { return x; }; 0; }));
    int a4 = sizeof(({ int n = 0; n = v<int> + f<int>(); n; }));
    int a5 = sizeof([](int x = v<int>) { return x; });
    (void)a1, (void)a2, (void)a3, (void)a4, (void)a5;
}
