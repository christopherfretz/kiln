// [module.interface]/2, [temp.inst]/3: an instantiation inside an `export`
// declares a friend that an instantiation outside one declared before. A friend
// is not exported, wherever its class is instantiated, so neither order is an
// exported redeclaration (WP-6408).
//@ std: c++20
//@ args: -x c++-module
export module m;
export template <int N> struct Tag { friend auto flag(Tag); };
export template <class T, int N> struct X { T *p; friend auto flag(Tag<N>) { return 0; } };

export template <class U> concept Sized = requires(U &u) { sizeof(u); };
constexpr bool a = Sized<X<int, 1>>;
export template <int N> concept Seen = requires { flag(Tag<N>{}); };
export inline constexpr int k = Seen<1> ? 5 : 3;
static_assert(k == 5);

constexpr int b = sizeof(Tag<2>);
export constexpr int c = sizeof(X<int, 2>);
static_assert(Seen<2>);

// Functions, function templates and a namespace, without an instantiation.
int f1(int);
export struct C1 { friend int f1(int); };
struct A;
struct B2 { friend int f2(A *); };
export struct C2 { friend int f2(A *); };
template <class T> int f3(T);
export struct C3 { template <class T> friend int f3(T); };
namespace n { int f4(int); }
export namespace n { struct C4 { friend int f4(int); }; }
