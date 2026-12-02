// [temp.explicit]/12, WP-3974: a redundant member class declaration leaves its members alone.
//@ expect: compile-pass
//@ std: c++23
template<class T> struct X { struct N { void f() {} }; };
extern template struct X<int>::N;
template void X<int>::N::f();
extern template struct X<int>;
