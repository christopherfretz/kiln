// Class template argument deduction substitutes a dependent template argument in the aliased type.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ requires: clang>=22
//@ diag: 16:5 error "no viable constructor or deduction guide for deduction of template arguments of 'GA4'"
//@ diag: 14:20 note "candidate template ignored: constraints not satisfied [with T = NoMember]"
//@ diag: 14:20 note "because substituted constraint expression is ill-formed: no type named 'X' in 'NoMember'"
//@ diag: 14:20 note "implicit deduction guide declared as 'template <class T> requires __is_deducible(GA4, G4<void_t<typename T::X>, T>) GA4(T) -> G4<void_t<typename T::X>, T>'"
//@ diag: 14:20 note "candidate template ignored: could not match 'G4<void_t<typename T::X>, T>' (aka 'G4<void, T>') against 'NoMember'"
//@ diag: 14:20 note "implicit deduction guide declared as 'template <class T> requires __is_deducible(GA4, G4<void_t<typename T::X>, T>) GA4(G4<void_t<typename T::X>, T>) -> G4<void_t<typename T::X>, T>'"
template <class...> using void_t = void;
template <class U, class T> struct G4 { G4(T) {} };
template <class T> using GA4 = G4<void_t<typename T::X>, T>;
struct NoMember {};
GA4 missing{NoMember{}};
