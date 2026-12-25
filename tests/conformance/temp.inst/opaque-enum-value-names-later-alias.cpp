// [temp.inst]/3: clang defines an out-of-class member enumeration at its
// opaque declaration, where a member declared after it has not been
// instantiated yet. WP-5944.
//@ std: c++20
//@ skip(gcc): GCC accepts the alias and crashes on the function
//@ expect: compile-fail
//@ strict-diags
//@ diag: 12:56 error "no member 'N' in 'B<int>'; it has not yet been instantiated"
//@ diag: 13:17 note "in instantiation of template class 'B<int>' requested here"
//@ diag: 11:51 note "not-yet-instantiated member is declared here"
template <class T> struct B { enum M : int; using N = M; };
template <class T> enum B<T>::M : int { X = 1, Y = int(N(8)) };
template struct B<int>;
