// There is no braced-init-list before C++11: the initializer of a compound
// literal in an unevaluated operand is unevaluated like the rest of it
// (WP-5599).
//@ expect: compile-ok
//@ std: c++98
template <class T> struct S { static const int k; };
template <class T> const int S<T>::k = T::nope;
struct A { int a; };
void h() { (void)sizeof((A){S<int>::k}); }
