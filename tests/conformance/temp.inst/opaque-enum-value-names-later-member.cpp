// [temp.inst]/3: clang defines an out-of-class member enumeration at its
// opaque declaration, where a member declared after it has not been
// instantiated yet. WP-5944.
//@ std: c++20
//@ skip(gcc): GCC accepts the alias and crashes on the function
//@ expect: compile-fail
//@ strict-diags
//@ diag: 12:59 error "no member 'f' in 'A<int>'; it has not yet been instantiated"
//@ diag: 13:17 note "in instantiation of template class 'A<int>' requested here"
//@ diag: 11:58 note "not-yet-instantiated member is declared here"
template <class T> struct A { enum M : int; static short f(M); };
template <class T> enum A<T>::M : int { X = 1, Y = sizeof(f(M(0))) };
template struct A<int>;
