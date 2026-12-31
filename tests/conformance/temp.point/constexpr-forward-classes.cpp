// [temp.inst]/5, [temp.expl.spec]: an undefined primary, a declared
// explicit specialization and an undefined member have no definition.
//@ expect: compile-ok
//@ std: c++20
//@ skip(clang): clang 19 and 22 instantiate each body at the early call
template<class T> constexpr void check() { static_assert(sizeof(T) > 0); }
template<class> struct A;
template<class> struct B {};
template<> struct B<int>;
template<class> struct C { struct Member; };
void use_a() { check<A<int>>(); }
void use_b() { check<B<int>>(); }
void use_c() { check<C<int>::Member>(); }
template<class> struct A {};
template<> struct B<int> {};
template<class T> struct C<T>::Member {};

template<class T> constexpr void cv() { ; static_assert((sizeof(T) > 0) && true); }
struct D;
void use_d() { cv<const D>(); }
struct D {};
