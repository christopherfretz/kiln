// Written-reference table (spec/ast.md §18.9): a call whose arguments
// convert to the element types of a trailing pack that takes no part in
// deduction (WP-5816). The `pack` calls have the rows of the
// `plain` twin, one parameter for each element: the chosen template, the
// conversion functions and constructors that convert the arguments, the
// lookup in the default argument of `FromAny`'s constructor template, and
// `Box<P>::type` of each element.
//@ written-refs: call-non-deduced-pack-conversion.refs
//@ args: --target=aarch64-unknown-linux-gnu -fkiln-written-ref-keys
//@ std: c++20
template <class...> struct List {};
template <class T> struct Id { using type = T; };
template <class T> struct Box { using type = typename Id<T>::type; };
template <class> using Drop = int *;
struct Conv { operator int *() const; };
struct ConvAny {
  template <class T> operator T *() const { return static_cast<typename Id<T>::type *>(nullptr); }
};
struct Str { Str(const char *); };
template <class T> struct St { using type = Str; };
namespace n {
struct A {};
int adl(A);
}
struct FromAny { template <class T, class = decltype(adl(T()))> FromAny(T); };
template <class T> struct Fa { using type = FromAny; };

template <class P, class Q>
int plain(List<P, Q>, typename Box<P>::type *, typename Box<Q>::type *) {
  return sizeof(typename Id<P>::type);
}
template <class... P> int pack(List<P...>, typename Box<P>::type *...) {
  return sizeof...(P);
}
int pack(...);

template <class P> int plain_ctor(List<P>, typename St<P>::type);
template <class... P> int pack_ctor(List<P...>, typename St<P>::type...);
int pack_ctor(...);

template <class P> int plain_any(List<P>, typename Fa<P>::type);
template <class... P> int pack_any(List<P...>, typename Fa<P>::type...);
int pack_any(...);

template <class P> int plain_drop(List<P>, Drop<P>);
template <class... P> int pack_drop(List<P...>, Drop<P>...);
int pack_drop(...);

int a = plain(List<char, long>(), nullptr, ConvAny());
int b = pack(List<char, long>(), nullptr, ConvAny());
int c = plain_ctor(List<char>(), "s");
int d = pack_ctor(List<char>(), "s");
int u = plain_any(List<char>(), n::A());
int v = pack_any(List<char>(), n::A());
int e = plain_drop(List<char>(), Conv());
int f = pack_drop(List<char>(), Conv());

// Failed candidates: one argument too many, and one that does not convert.
int g = pack(List<char>(), Conv(), Conv());
int h = pack(List<char>(), Str("s"));
int k = pack_drop(List<char>(), 1);
