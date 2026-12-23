// [temp.friend], [class.friend]: an uninstantiated class template's friend
// declaration naming a using-declaration of a base not known to be a base
// because the class has a dependent base (`struct D : M<T> { using B::f; }`,
// recorded as an `UnresolvedUsingValue`) is accepted by clang 19/22 and GCC
// 14, whereas kiln currently matches at template definition and rejects
// (WP-5528 follow-up).
//@ expect: compile-ok
//@ std: c++20
//@ xfail(kiln): WP-5528 follow-up, uninstantiated friend naming an unresolved using-declaration through a dependent base is rejected at definition

struct B { void f(); };
template<class T> struct M : B {};
template<class T> struct D : M<T> { using B::f; };
template<class U> struct K { friend void D<U>::f(); };
