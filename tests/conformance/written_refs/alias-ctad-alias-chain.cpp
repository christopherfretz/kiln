// Class template argument deduction checks the underlying alias template's default argument.
// The instantiated member lookup selects the derived class's X.
//@ std: c++20
//@ written-refs: alias-ctad-alias-chain.refs
struct Base { struct X { int m; }; };
namespace n { struct S : Base { struct X { int m; }; }; }
template <class...> using void_t = void;
template <class T> struct G3 { G3(T) {} };
template <class T, class = void_t<typename T::X>> using GA3 = G3<T>;
template <class T> using Relay = GA3<T>;
Relay ga{n::S{}};
static_assert(__is_same(decltype(ga), G3<n::S>));
