// [temp.point]/7: a member of a non-template class may wait, even
// through cv-qualification.
//@ expect: compile-ok
//@ std: c++20
//@ skip(clang): clang 19 and 22 instantiate the body at the early call
template<class T> constexpr void cv() { ; static_assert((sizeof(T) > 0) && true); }
struct Outer { struct D; };
void use_d() { cv<const Outer::D>(); }
struct Outer::D {};
