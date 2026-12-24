// [over.match.class.deduct]/3, [temp.constr.normal]/1.4 at level 19: every
// guide of an alias template has the deducibility constraint, so ordering
// the constructor's guide and the declared one compares two constrained
// templates and the invalid argument, which an atom names, is an error. The
// class template's own guides are not: one side is unconstrained.
//@ std: c++20
//@ expect: compile-fail
//@ requires: clang<22
//@ strict-diags
//@ diag: 16:46 error "no type named 'x' in 'Z'"
//@ diag: 18:33 note "while substituting into concept arguments here"
struct Y { static constexpr bool v = true; };
struct Z {};
template <class T> concept V = T::v;
template <class T> concept Any = sizeof(T *) > 0;
template <class A, class T> concept Nx = Any<typename A::x>;
template <class T> struct G { G(T, int); };
template <class T> requires (Nx<Z, T> || V<T>) G(T, int) -> G<T>;
template <class T> using A = G<T>;
using C = decltype(G{Y{}, 1});
using R = decltype(A{Y{}, 1});
