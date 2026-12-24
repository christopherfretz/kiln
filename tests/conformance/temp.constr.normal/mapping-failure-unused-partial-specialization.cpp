// [temp.constr.normal]/1.4: a partial specialization with the arguments of
// its unconstrained primary template is compared with it at the declaration,
// so the invalid argument is an error although nothing uses it, as in GCC.
// clang 22 reports it only for a use, clang 19 never. A recorded deviation
// (docs/status/deviations.md).
//@ std: c++20
//@ expect: compile-fail
//@ args: -fclang-compat=22
//@ skip(clang): clang 22 reports the invalid argument only for a use
//@ strict-diags
//@ diag: 18:58 error "no type named 'x' in 'Z'"
//@ diag: 21:33 note "while substituting into concept arguments here"
//@ diag: 19:58 error "no type named 'y' in 'Z'"
//@ diag: 23:33 note "while substituting into concept arguments here"
struct Z {};
template <class T> concept V = T::v;
template <class T> concept Any = sizeof(T *) > 0;
template <class A, class T> concept Nx = Any<typename A::x>;
template <class A, class T> concept Ny = Any<typename A::y>;
template <class T> struct S {};
template <class T> requires (Nx<Z, T> || V<T>) struct S<T> {};
template <class T> constexpr int n = 0;
template <class T> requires (Ny<Z, T> || V<T>) constexpr int n<T> = 1;
