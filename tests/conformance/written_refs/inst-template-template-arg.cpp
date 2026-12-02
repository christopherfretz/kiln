// Per-specialization entries (spec/ast.md §18.9.4, WP-3919): a dependent
// template name `T::template Z` written as a template template argument
// or as a template template parameter's default. The instantiation
// resolves it to the member template of the substituted class and
// records the row on its entry (and on its qualifier's dependent
// components); in a member template's head the class's instantiation
// rebuilds it, written where the pattern's was. A pack expansion gets a
// row per element. Templates never instantiated record nothing, and
// nothing is a miss.
//@ written-refs: inst-template-template-arg.refs
//@ std: c++20
namespace n { struct S { template <class> struct Z { int m; }; }; }
namespace m { struct T { template <class> struct Z { long m; }; }; }
template <template <class> class Tm> struct Def2 { Tm<int> z; };
template <class T> struct W { Def2<T::template Z> d; };
W<n::S> w1;
W<m::T> w1b;
template <class T> int fb() { Def2<T::template Z> d; return sizeof(d); }
int w2 = fb<n::S>();
template <class P> struct TT { template <class T, template <class> class Tm = T::template Z> struct I { Tm<int> z; }; };
TT<int>::I<n::S> t9;
template <class P> struct TT2 { template <class T, template <class> class Tm = T::template Z> static int g(T) { return sizeof(Tm<int>); } };
int t9b = TT2<int>::g(n::S{});
template <class T, template <class> class Tm = T::template Z> struct TopT { Tm<int> z; };
TopT<n::S> t9c;
template <class P> struct O { template <class R> struct M { template <class T, template <class> class Tm = T::template Z> static int g(T) { return sizeof(Tm<int>); } }; };
int o = O<int>::M<long>::g(n::S{});
template <template <class> class... Tms> struct DefP { int k = sizeof...(Tms); };
template <class... Ts> struct WP { DefP<Ts::template Z...> d; };
WP<n::S, m::T> wp;
template <class T> struct WU { Def2<T::template Z> d; };
template <class T> int fu() { Def2<T::template Z> d; return sizeof(d); }
template <class P> struct TU { template <class T, template <class> class Tm = T::template Z> struct I { Tm<int> z; }; };
TU<int> tu;
