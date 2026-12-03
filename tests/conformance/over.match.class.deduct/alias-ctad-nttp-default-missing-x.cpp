// Class template argument deduction substitutes the alias template's default constant argument.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 14:5 error "no viable constructor or deduction guide for deduction of template arguments of 'GA3'"
//@ diag: 12:51 note "candidate template ignored: constraints not satisfied [with T = NoMember]"
//@ diag: 12:51 note "cannot deduce template arguments for 'GA3' from 'G3<NoMember>'"
//@ diag: 12:51 note "implicit deduction guide declared as 'template <class T> requires __is_deducible(GA3, G3<T>) GA3(T) -> G3<T>'"
//@ diag: 12:51 note "candidate template ignored: could not match 'G3<T>' against 'NoMember'"
//@ diag: 12:51 note "implicit deduction guide declared as 'template <class T> requires __is_deducible(GA3, G3<T>) GA3(G3<T>) -> G3<T>'"
template <class T> struct G3 { G3(T) {} };
template <class T, int N = sizeof(typename T::X)> using GA3 = G3<T>;
struct NoMember {};
GA3 missing{NoMember{}};
