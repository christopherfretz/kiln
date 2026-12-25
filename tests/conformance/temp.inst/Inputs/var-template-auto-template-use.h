// WP-6004: `auto` variable template specializations that only a template's own
// text odr-uses. Nothing dependent is in the use, so it is made where it is
// written ([basic.def.odr]/4), whether or not the template is ever
// instantiated.
inline int starts[128];
inline int e(int i) { return starts[i] += 1; }
template <int I> inline auto v = e(I);
template <auto *> struct X { static constexpr bool ok = true; };
template <auto *> concept P = true;

template <class T> void parameter(X<&v<1>>) {}
template <class T> X<&v<2>> result() { return {}; }
template <class T> auto trailing() -> X<&v<3>> { return {}; }
template <class T> using Alias = X<&v<4>>;
template <class T> concept Pointer = X<&v<5>>::ok;
template <class T> requires P<&v<6>> void constrained() {}
inline void abbreviated(auto, X<&v<7>>) {}
inline auto lambda = [](auto, X<&v<8>>) {};
template <auto &R = v<9>> struct Plugin {};
template <class T, class U = X<&v<10>>> struct Default {};
template <class T, X<&v<11>> = X<&v<11>>{}> struct Value {};
template <class T> void excepts() noexcept(X<&v<12>>::ok) {}
struct Convert { template <class T> explicit(X<&v<13>>::ok) Convert(T) {} };
template <class T> struct Guided { Guided(T) {} };
template <class T> Guided(T, X<&v<14>>) -> Guided<T>;
template <class T> inline int written = v<15>;
template <class T> inline auto deduced = v<16>;
template <class T> requires P<&v<21>> struct Class {};

// The other types a specialization takes from its initializer.
struct Object { int i; Object(int i) : i(e(i)) {} ~Object() {} };
template <int I> inline auto object = Object(I);
template <int I> inline auto &reference = *new int(e(I));
template <int I> inline decltype(auto) same = e(I);
template <int I> inline auto *pointer = new int(e(I));
template <int I, int = 0> inline int partial = 0;
template <int I> inline auto partial<I, 1> = e(I);
template <class T> int others_body() { return reference<32>; }
template <class T> void others(X<&object<31>>, X<&same<33>>, X<&pointer<34>>,
                               X<&partial<35, 1>>) {}
namespace n { template <int I> inline auto v = e(I); }
struct M { template <int I> static inline auto v = e(I); };
template <class T> struct C { static inline auto v = e(sizeof(T)); };
template <class T> void scopes(X<&n::v<36>>, X<&M::v<37>>, X<&C<char[38]>::v>) {}

// In a body: used when the template is instantiated, and none of these is (as
// clang; g++ 16.1 starts <19> and <20>).
template <class T> int body() { return v<17>; }
template <class T> struct Member { int m = v<18>; };
template <class T> struct Derived : X<&v<19>> {};
template <class T> void asserts() { static_assert(X<&v<20>>::ok); }

// Not odr-uses: these start nothing.
template <class T> void types(decltype(v<41>), int (*)[sizeof(v<42>)]) {}
template <class T> void unevaluated() noexcept(noexcept(v<43>)) {}
template <class T> concept Requires = requires { v<44>; };
// A use that depends on a parameter, in templates that are not instantiated.
template <int I> void dependent(X<&v<I>>) {}
template <int I> int dependent_body() { return v<I + 45>; }
