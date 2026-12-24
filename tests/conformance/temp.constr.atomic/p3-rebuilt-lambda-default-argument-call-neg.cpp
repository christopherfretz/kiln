// [temp.param]/18, [expr.prim.lambda.closure]/1: the constraint of a lambda that
// is not generic, in a default template argument of a member template, names the
// member template's own parameter `X`, so each use has a closure type of its
// own. Their numbers would depend on the order of the uses in the file, and two
// files could give one symbol to two functions: kiln refuses the call
// (WP-5697). g++ accepts it. A lambda that is never called at run time is
// accepted (`size`).
//@ std: c++20
//@ expect: compile-fail
//@ skip(clang): clang 19 and 22 crash
//@ strict-diags
//@ diag: 41:141 error "calling a lambda in a default template argument of a member template is not supported when it names a template parameter of that template"
//@ diag: 47:22 note "in instantiation of function template specialization '("
//@ diag: 39:125 error "calling a lambda in a default template argument of a member template is not supported when it names a template parameter of that template"
//@ diag: 48:24 note "in instantiation of static data member 'Constant<int>::value<int>' requested here"
//@ diag: 25:125 error "calling a lambda in a default template argument of a member template is not supported when it names a template parameter of that template"
//@ diag: 43:17 note "in instantiation of function template specialization 'S<int>::constraint<int, S<int>::"
//@ diag: 26:126 error "calling a lambda in a default template argument of a member template is not supported when it names a template parameter of that template"
//@ diag: 44:17 note "in instantiation of function template specialization 'S<int>::parameter<int, S<int>::"
//@ diag: 29:21 error "calling a lambda in a default template argument of a member template is not supported when it names a template parameter of that template"
//@ diag: 45:17 note "in instantiation of function template specialization 'S<int>::converted<int, S<int>::"
//@ diag: 33:37 error "calling a lambda in a default template argument of a member template is not supported when it names a template parameter of that template"
//@ diag: 46:30 note "in instantiation of member function 'S<int>::Member<int>::call' requested here"
template <class T> struct S {
  template <class X, class D = decltype([](int) requires (sizeof(X) == 4) { return 4; })> static int constraint(X) { return D()(0); }
  template <class X, class D = decltype([](X x) requires (sizeof(X) == 4) { return x; })> static int parameter(X x) { return D()(x); }
  template <class X, class D = decltype([](int) requires (sizeof(X) == 4) { return 4; })> static int converted(X) {
    int (*f)(int) = nullptr;
    int (*g)(int) = D();
    return f == nullptr && g != nullptr;
  }
  template <class X, class D = decltype([](int) requires (sizeof(X) == 4) { return 4; })> struct Member {
    static int call() { return (int)D()(0); }
  };
  template <class X, int D = (int)sizeof([](X x) requires (sizeof(X) < 9) { return x; }(0))> static constexpr int size = D;
};
// A member of the specialization, called in a constant expression.
template <class T> struct Constant {
  template <class X, class D = decltype([](int) requires (sizeof(X) == 4) { return 4; })> static constexpr int value = (int)D()(0);
};
template <class T> inline auto variable = []<class X, class D = decltype([](int) requires (sizeof(X) == 4) { return 4; })>(X) { return (int)D()(0); };
static_assert(S<int>::size<int> == 4 && S<int>::size<char> == 1);
int b = S<int>::constraint(1);
int c = S<int>::parameter(1);
int d = S<int>::converted(1);
int e = S<int>::Member<int>::call();
int f = variable<int>(1);
int g = Constant<int>::value<int>;
