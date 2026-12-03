// The argument type has X but no Nope.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 16:5 error "no viable constructor or deduction guide for deduction of template arguments of 'GA3'"
//@ diag: 15:54 note "candidate template ignored: constraints not satisfied [with T = n::S]"
//@ diag: 15:54 note "cannot deduce template arguments for 'GA3' from 'G3<n::S>'"
//@ diag: 15:54 note "implicit deduction guide declared as 'template <class T> requires __is_deducible(GA3, G3<T>) GA3(T) -> G3<T>'"
//@ diag: 15:54 note "candidate template ignored: could not match 'G3<T>' against 'n::S'"
//@ diag: 15:54 note "implicit deduction guide declared as 'template <class T> requires __is_deducible(GA3, G3<T>) GA3(G3<T>) -> G3<T>'"
struct Base { struct X { int m; }; };
namespace n { struct S : Base { struct X { int m; }; }; }
template <class...> using void_t = void;
template <class T> struct G3 { G3(T) {} };
template <class T, class = void_t<typename T::Nope>> using GA3 = G3<T>;
GA3 ga{n::S{}};
