// [module.interface], [temp.inst]. The cast first instantiates X<int, 1>.
//@ expect: compile-ok
//@ std: c++20
//@ xfail(kiln): WP-6353 follow-up, the friend of Tag<1> is diagnosed as an exported redeclaration of flag with module linkage
//@ args: -x c++-module
export module m;
export template <int N> struct Tag { friend auto flag(Tag); };
export template <class T, int N> struct X { T *p; friend auto flag(Tag<N>) { return 0; } };
export template <class U> concept Cast = requires(U &u) { static_cast<U &>(u); };
constexpr bool a = Cast<X<int, 1>>;
export template <int N> concept Seen = requires { flag(Tag<N>{}); };
export inline constexpr int k = Seen<1> ? 5 : 3;
