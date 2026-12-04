// The argument type has X but no Nope.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 12:57 error "no type named 'Nope' in 'n::S'"
//@ diag: 13:20 note "while building implicit deduction guide first needed here"
//@ diag: 13:20 note "while building implicit deduction guide first needed here"
struct Base { struct X { int m; }; };
namespace n { struct S : Base { struct X { int m; }; }; }
template <class...> using void_t = void;
template <class T, class U> struct G5 { G5(T, U, void*) {} };
template <class T, class U> G5(T, U, void_t<typename T::Nope>*) -> G5<T, U>;
template <class U> using GA5 = G5<n::S, U>;
GA5 g{n::S{}, 1, nullptr};
