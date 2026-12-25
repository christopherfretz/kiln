// [expr.prim.req.nested]/1, [temp.constr.op]/3: p1-partial-left-fails-generic-lambda.cpp
// in a member alias template of a class that names a member type by a
// using-declaration (WP-5771).
//@ expect: compile-ok
//@ std: c++20
//@ skip(clang): clang 19 does not accept it
//@ xfail(kiln): WP-6580, an internal error for the operand that still depends on the parameter of the alias template
struct X {};
template <bool V> struct B { static constexpr bool v = V; };
template <class W> struct Base { using type = W; };
template <class T> struct M : Base<T> {
  using typename Base<T>::type;
  template <class U> using A = B<requires { requires sizeof(type) == 99 || (sizeof(typename T::q) > 0) || sizeof(U) == 4; }>;
};
static_assert(M<X>::A<int>::v);
