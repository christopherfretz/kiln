// [temp.friend], [class.friend]: an uninstantiated class template's friend
// declaration naming a member introduced by a dependent-base
// using-declaration (`friend void DD<U>::f();`) is accepted by clang 19/22
// and GCC 14, whereas kiln currently rejects it at template definition
// (WP-5528 follow-up).
//@ expect: compile-ok
//@ std: c++20
//@ xfail(kiln): WP-5528 follow-up, uninstantiated friend naming a dependent-base using-declaration is rejected at definition

template<class T> struct DB { void f(); };
template<class T> struct DD : DB<T> { using DB<T>::f; };
template<class U> struct K1 { friend void DD<U>::f(); };
