// Forming an alias deduction guide can resolve a name in its parameter
// type before a guide specialization exists.
//@ std: c++20
//@ written-refs: alias-ctad-pre-key.refs
struct Base { struct X { int m; }; };
namespace n { struct S : Base { struct X { int m; }; }; }
template <class...> using void_t = void;
template <class T, class U> struct G5 { G5(T, U, void*) {} };
template <class T, class U> G5(T, U, void_t<typename T::X>*) -> G5<T, U>;
template <class U> using GA5 = G5<n::S, U>;
GA5 g{n::S{}, 1, nullptr};
static_assert(__is_same(decltype(g), G5<n::S, int>));

// A non-template source guide checks the alias's default before any
// guide specialization exists. The implicit guide cannot deduce T.
struct Tag {};
template<class T> struct Identity { using type = T; };
template<class T> struct G6 { G6(typename Identity<T>::type, Tag) {} };
G6(n::S, Tag) -> G6<n::S>;
template<class T, class = void_t<typename T::X>> using GA6 = G6<T>;
GA6 non_template{n::S{}, Tag{}};
static_assert(__is_same(decltype(non_template), G6<n::S>));
