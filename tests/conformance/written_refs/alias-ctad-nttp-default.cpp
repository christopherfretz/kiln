// Class template argument deduction substitutes the alias template's default constant argument.
// The instantiated member lookup selects the derived class's X.
//@ std: c++20
//@ written-refs: alias-ctad-nttp-default.refs
struct Base { struct X { int m; }; };
namespace n { struct S : Base { struct X { int m; }; }; }
template <class T> struct G3 { G3(T) {} };
template <class T, int N = sizeof(typename T::X)> using GA3 = G3<T>;
GA3 ga{n::S{}};
static_assert(__is_same(decltype(ga), G3<n::S>));
