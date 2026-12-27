// Deduced return types with abi tags, by scope.
struct __attribute__((abi_tag("t"))) T { int v; };
namespace n {
    template <class X> auto m(X) { return T(); }
    inline namespace i { template <class X> auto k(X) { return T(); } }
}
namespace std {
    template <class X> auto m(X) { return T(); }
    inline namespace __x { template <class X> auto k(X) { return T(); } }
}
namespace { template <class X> auto q(X) { return T(); } }
extern "C++" { template <class X> auto r(X) { return T(); } }
template <class X> static auto s(X) { return T(); }
struct F { template <class X> friend auto fr(X, F) { return T(); } };
template <class X> auto u(X, T*) { return T(); }
template <class X, class Y> auto w(X) { return Y(); }
template <class X> decltype(auto) dc(X) { static T t; return (t); }
template <class X> [[gnu::abi_tag("t")]] auto ta(X) { return T(); }
template <class X> [[gnu::abi_tag("q")]] auto tb(X) { return T(); }
template <class X> auto ea(X) { return T(); }
template auto ea<long>(long);
template <> auto ea<char>(char) { return T(); }
int use() {
    n::m(1); n::k(1); std::m(1); std::k(1); q(1); r(1); s(1); fr(1, F()); u(1, 0); w<int, T>(1);
    dc(1); ta(1); tb(1); ea(1); ea('c'); return 0;
}
