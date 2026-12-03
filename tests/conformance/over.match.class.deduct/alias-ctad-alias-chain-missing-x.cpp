// Class template argument deduction checks the underlying alias template's default argument.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 16:7 error "no viable constructor or deduction guide for deduction of template arguments of 'Relay'"
//@ diag: 14:20 note "candidate template ignored: constraints not satisfied [with T = NoMember]"
//@ diag: 13:51 note "cannot deduce template arguments for 'GA3' from 'G3<NoMember>'"
//@ diag: 14:20 note "implicit deduction guide declared as 'template <class T> requires __is_deducible(GA3, G3<T>) && __is_deducible(Relay, G3<T>) Relay(T) -> G3<T>'"
//@ diag: 14:20 note "candidate template ignored: could not match 'G3<T>' against 'NoMember'"
//@ diag: 14:20 note "implicit deduction guide declared as 'template <class T> requires __is_deducible(GA3, G3<T>) && __is_deducible(Relay, G3<T>) Relay(G3<T>) -> G3<T>'"
template <class...> using void_t = void;
template <class T> struct G3 { G3(T) {} };
template <class T, class = void_t<typename T::X>> using GA3 = G3<T>;
template <class T> using Relay = GA3<T>;
struct NoMember {};
Relay missing{NoMember{}};
