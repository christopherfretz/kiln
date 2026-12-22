// [temp.friend], [class.friend]: an uninstantiated class template's friend
// declaration naming a class whose lookup set mixes a non-dependent base
// using-shadow (`using A::f;`) with a dependent-base `UnresolvedUsingValue`
// (`using B<T>::f;`) is accepted by clang 19/22 and GCC 14, whereas kiln
// currently matches at template definition and rejects with "cannot befriend
// target of using declaration" (WP-5528 follow-up).
//@ expect: compile-ok
//@ std: c++20
//@ xfail(kiln): WP-5528 follow-up, uninstantiated friend naming a mixed using-shadow and unresolved using-declaration is rejected at definition

struct A { void f(int); };
template<class T> struct B { void f(); };
template<class T> struct D : A, B<T> { using A::f; using B<T>::f; };
template<class U> struct K { friend void D<U>::f(int); };
