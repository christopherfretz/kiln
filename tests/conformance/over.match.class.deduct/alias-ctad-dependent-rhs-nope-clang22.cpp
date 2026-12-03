// The argument type has X but no Nope.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ requires: clang>=22
//@ diag: 17:5 error "no viable constructor or deduction guide for deduction of template arguments of 'GA4'"
//@ diag: 16:20 note "candidate template ignored: constraints not satisfied [with T = n::S]"
//@ diag: 16:20 note "because substituted constraint expression is ill-formed: no type named 'Nope' in 'n::S'"
//@ diag: 16:20 note "implicit deduction guide declared as 'template <class T> requires __is_deducible(GA4, G4<void_t<typename T::Nope>, T>) GA4(T) -> G4<void_t<typename T::Nope>, T>'"
//@ diag: 16:20 note "candidate template ignored: could not match 'G4<void_t<typename T::Nope>, T>' (aka 'G4<void, T>') against 'n::S'"
//@ diag: 16:20 note "implicit deduction guide declared as 'template <class T> requires __is_deducible(GA4, G4<void_t<typename T::Nope>, T>) GA4(G4<void_t<typename T::Nope>, T>) -> G4<void_t<typename T::Nope>, T>'"
struct Base { struct X { int m; }; };
namespace n { struct S : Base { struct X { int m; }; }; }
template <class...> using void_t = void;
template <class U, class T> struct G4 { G4(T) {} };
template <class T> using GA4 = G4<void_t<typename T::Nope>, T>;
GA4 ga{n::S{}};
