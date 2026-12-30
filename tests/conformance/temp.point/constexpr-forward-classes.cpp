// [temp.inst]/5, [temp.expl.spec]: an undefined primary, a declared
// explicit specialization and an undefined member have no definition.
//@ expect: compile-ok
//@ std: c++20
//@ skip(clang): clang 19 and 22 instantiate each body at the early call
template<class T> constexpr int size_of() { return sizeof(T); }
template<class> struct A;
template<class> struct B {};
template<> struct B<int>;
template<class> struct C { struct Member; };
int use_a() { return size_of<A<int>>(); }
int use_b() { return size_of<B<int>>(); }
int use_c() { return size_of<C<int>::Member>(); }
template<class> struct A {};
template<> struct B<int> {};
template<class T> struct C<T>::Member {};
