// [dcl.fct]/4, [expr.prim.req.general]/4: `requires(void_t<T>)`. The one
// unnamed parameter is `void` for every argument, but names T: its arguments
// are substituted, and the list is empty (WP-6276). GCC gives the same but does
// not substitute `typename T::type` in it (so its `Member<int>` holds); clang makes
// the expression false.
//@ expect: run
//@ std: c++20
//@ stdout: 1 1 0 1
//@ skip(clang): clang gives false for a substituted requires-expression with a `void` parameter
extern "C" int printf(const char *, ...);
template <class...> using void_t = void;
struct Typed { using type = int; };
template <class T> concept A = requires(void_t<T>) { 1; };
template <class T> concept B = requires(void_t<T>) { T(); };
template <class T> concept Member = requires(void_t<typename T::type>) { 1; };
template <class... T> concept Packed = requires(void_t<T...>) { 1; };
static_assert(A<int> && A<void> && B<int> && !B<int &>);
static_assert(Member<Typed> && !Member<int>);
static_assert(Packed<> && Packed<int> && Packed<int, void>);
// not the empty list: named, or with an element of a pack
template <class T> concept Named = requires(void_t<T> t) { 1; };
template <class... T> concept Expanded = requires(void_t<T>...) { 1; };
static_assert(!Named<int> && Expanded<> && !Expanded<int>);
template <class T> struct S { static constexpr bool v = requires(void_t<T>) { T(); }; };
template <class T> struct Outer {
  template <class U> static constexpr bool both = requires(void_t<T, U>) { T(); U(); };
  template <class U> static constexpr bool member = requires(void_t<typename T::type, typename U::type>) { 1; };
};
static_assert(Outer<int>::both<int> && !Outer<int>::both<int &> && !Outer<int &>::both<int>);
static_assert(Outer<Typed>::member<Typed> && !Outer<Typed>::member<int>);
template <bool X> struct BC { static int k() { return X; } };
auto generic = []<class T>(T *) { return requires(void_t<T>) { T(); } ? 1 : 0; };
int main() {
  int i = 0;
  printf("%d %d %d %d\n", BC<S<int>::v>::k(), BC<A<int>>::k(), BC<S<int &>::v>::k(), generic(&i));
}
