// Class template argument deduction substitutes a dependent template argument in the aliased type.
// The instantiated member lookup selects the derived class's X.
//@ std: c++20
//@ written-refs: alias-ctad-dependent-rhs.refs
struct Base { struct X { int m; }; };
namespace n { struct S : Base { struct X { int m; }; }; }
template <class...> using void_t = void;
template <class U, class T> struct G4 { G4(T) {} };
template <class T> using GA4 = G4<void_t<typename T::X>, T>;
GA4 ga{n::S{}};
static_assert(__is_same(decltype(ga), G4<void, n::S>));
