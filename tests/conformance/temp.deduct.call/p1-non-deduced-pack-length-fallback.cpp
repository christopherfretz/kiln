// [temp.deduct.call]/1: an argument may stay unmatched by a trailing pack
// that is a non-deduced context only when the packs its pattern names are
// known to have one element per argument. With another number the template
// drops out before its function type is formed: `Hard` and `NotEmpty` would
// be errors outside the immediate context.
//@ std: c++20
//@ expect: compile-ok
template <class...> struct List {};
template <class T> struct Box { using type = int; };
template <class T, class U> struct Two { using type = int; };
template <class T> struct Is { static constexpr bool value = true; };
template <bool, class T> struct EnableIf {};
template <class T> struct EnableIf<true, T> { using type = T; };
template <bool> struct Bool { using type = int; };
template <template <class> class> struct Tt { using type = int; };
template <class> using Drop = int *;
template <class T> struct Hard { static_assert(sizeof(T) == 0); using type = char; };
template <class... P> struct NotEmpty { static_assert(sizeof...(P) != 0); using type = char; };
template <class... P> struct OnlyEmpty { static_assert(sizeof...(P) == 0); using type = char; };
struct S { static constexpr int n = 3; static int sf(); template <class> struct reb {}; };

namespace qualifier {
template <class... P> typename Hard<List<P...>>::type f(List<P...>, typename EnableIf<Is<P>::value, int>::type *...);
template <class... P> typename NotEmpty<P...>::type g(List<P...>, typename EnableIf<Is<P>::value, int>::type *...);
char (&f(...))[2];
char (&g(...))[2];
static_assert(sizeof(f(List<int>())) == 2);
static_assert(sizeof(f(List<int>(), nullptr, nullptr)) == 2);
static_assert(sizeof(f(List<int, int>(), nullptr)) == 2);
static_assert(sizeof(g(List<>(), nullptr)) == 2);
static_assert(sizeof(g(List<int>(), nullptr)) == 1);
}

namespace bound {
template <class... P> typename Hard<List<P...>>::type f(List<P...>, int (*...x)[P::n]);
char (&f(...))[2];
static_assert(sizeof(f(List<S>())) == 2);
static_assert(sizeof(f(List<S>(), nullptr, nullptr)) == 2);
static_assert(sizeof(f(List<S, S>(), nullptr)) == 2);
}

namespace call {
template <class... P> typename Hard<List<P...>>::type f(List<P...>, decltype(P::sf()) *...);
char (&f(...))[2];
static_assert(sizeof(f(List<S>())) == 2);
static_assert(sizeof(f(List<S>(), nullptr, nullptr)) == 2);
static_assert(sizeof(f(List<S, S>(), nullptr)) == 2);
}

namespace trait {
template <class... P> typename Hard<List<P...>>::type f(List<P...>, typename Bool<__is_same(P, S)>::type *...);
char (&f(...))[2];
static_assert(sizeof(f(List<S>())) == 2);
static_assert(sizeof(f(List<S>(), nullptr, nullptr)) == 2);
static_assert(sizeof(f(List<S, S>(), nullptr)) == 2);
}

namespace transform {
template <class... P> typename Hard<List<P...>>::type f(List<P...>, __remove_cvref(P) *...);
char (&f(...))[2];
static_assert(sizeof(f(List<S>())) == 2);
static_assert(sizeof(f(List<S>(), nullptr, nullptr)) == 2);
static_assert(sizeof(f(List<S, S>(), nullptr)) == 2);
}

namespace rebind {
template <class... P> typename Hard<List<P...>>::type f(List<P...>, typename Tt<P::template reb>::type *...);
char (&f(...))[2];
static_assert(sizeof(f(List<S>())) == 2);
static_assert(sizeof(f(List<S>(), nullptr, nullptr)) == 2);
static_assert(sizeof(f(List<S, S>(), nullptr)) == 2);
}

// A function parameter pack is as long as the packs of its own pattern, and a
// second pack counts too.
namespace several {
template <class... P, class... Q> typename Hard<List<P...>>::type f(List<P...>, List<Q...>, typename Two<P, Q>::type *...);
char (&f(...))[2];
static_assert(sizeof(f(List<int>(), List<int, int>(), nullptr)) == 2);
static_assert(sizeof(f(List<int>(), List<>(), nullptr)) == 2);
}

// `decltype(a)` is as long as `P`.
namespace parameter {
template <class... P> char c(P... a, typename Box<decltype(a)>::type *... b);
static_assert(sizeof(c<int>(1, nullptr)) == 1);
}

// `P` is seen in the pattern, `Q` only inside a lambda: the length is not
// known, so the mismatch of the argument stands.
namespace unknown {
template <class... P, class... Q> typename Hard<List<P...>>::type f(List<P...>, List<Q...>, typename Two<P, decltype([] { return Q(); })>::type *...);
char (&f(...))[2];
static_assert(sizeof(f(List<int>(), List<int, int>(), nullptr)) == 2);
}

// A pack deduced as empty is deduced.
namespace empty {
template <class A, class B> struct Pair {};
template <class... P> typename OnlyEmpty<P...>::type f(List<P...>, P &&...);
template <class... P> typename OnlyEmpty<P...>::type g(List<P...>, P...);
template <class... P> typename OnlyEmpty<P...>::type h(List<P...>, const P &...);
template <class... P> typename OnlyEmpty<P...>::type p(List<P...>, Pair<P, int> *...);
char (&f(...))[2];
char (&g(...))[2];
char (&h(...))[2];
char (&p(...))[2];
static_assert(sizeof(f(List<>())) == 1);
static_assert(sizeof(f(List<>(), 1)) == 2);
static_assert(sizeof(g(List<>(), 1)) == 2);
static_assert(sizeof(h(List<>(), 1)) == 2);
static_assert(sizeof(p(List<>(), (Pair<int, int> *)nullptr)) == 2);
// Not `P`, which only an expansion inside the empty one names.
template <class... Q, class... P> char q(List<Pair<Q, List<P...>>...>, P...);
char (&q(...))[2];
static_assert(sizeof(q(List<>(), 1)) == 1);
}

// After another pack the arguments must be as many as both packs together.
namespace total {
template <class... P> typename Hard<List<P...>>::type f(List<P...>, typename Box<P>::type *..., typename Box<P>::type *...);
template <class... P> typename Hard<List<P...>>::type g(List<P...>, P..., Drop<P>...);
template <class... P> char h(List<P...>, typename Box<P>::type *..., typename Box<P>::type *...);
template <class... P> typename Hard<List<P...>>::type k(List<P...>, Drop<P>..., typename Box<P>::type *...);
template <class... P> char m(List<P...>, P..., P *...);
char (&f(...))[2];
char (&g(...))[2];
char (&h(...))[2];
char (&k(...))[2];
char (&m(...))[2];
static_assert(sizeof(f(List<int>())) == 2);
static_assert(sizeof(f(List<int>(), nullptr)) == 2);
static_assert(sizeof(f(List<int>(), nullptr, nullptr, nullptr)) == 2);
static_assert(sizeof(g(List<int>(), 1)) == 2);
// As many arguments, but one does not match its own pack, or does not convert
// to a type that depends on no template parameter.
static_assert(sizeof(g(List<int>(), nullptr, nullptr)) == 2);
static_assert(sizeof(g(List<int>(), 1, 1)) == 2);
static_assert(sizeof(k(List<int>(), 1, nullptr)) == 2);
static_assert(sizeof(m(List<int>(), 1, 1)) == 2);
static_assert(sizeof(h(List<int>(), nullptr)) == 2);
static_assert(sizeof(h(List<int>(), nullptr, nullptr)) == 1);
static_assert(sizeof(m(List<int>(), 1, (int *)nullptr)) == 1);
static_assert(sizeof(h(List<int, int>(), nullptr, nullptr, nullptr, nullptr)) == 1);
// One argument too many for packs that deduce, too.
template <class... P> typename Hard<List<P...>>::type n(List<P...>, P..., P &&...);
char (&n(...))[2];
static_assert(sizeof(n(List<int>(), 1, 1, 1)) == 2);
// Each argument belongs to its own pack.
template <class... P> char o(List<P...>, typename Box<P>::type *..., P &...);
char (&o(...))[2];
extern int iv;
static_assert(sizeof(o(List<int>(), nullptr, iv)) == 1);
}

// An ellipsis after the packs takes no argument that is one too many for them.
namespace ellipsis {
template <class... P> struct One { static_assert(sizeof...(P) == 1); using type = char; };
template <class... P> typename One<P...>::type f(List<P...>, P..., P &&..., ...);
template <class... P> typename One<P...>::type g(List<P...>, P &&..., ...);
char (&f(...))[2];
char (&g(...))[2];
static_assert(sizeof(f(List<int>(), 1, 1)) == 1);
static_assert(sizeof(f(List<int>(), 1, 1, 1)) == 2);
static_assert(sizeof(g(List<int>(), 1)) == 1);
static_assert(sizeof(g(List<int>(), 1, 1)) == 2);
}

// A pack given explicitly is not longer than given when the pattern names
// another pack too, and not shorter in any case.
namespace given {
template <class... P> char f(typename Box<P>::type *...);
template <class... P, class... Q> char g(List<Q...>, typename Two<P, Q>::type *...);
template <class...> char (&f(...))[2];
template <class...> char (&g(...))[2];
static_assert(sizeof(f<int, char>(nullptr)) == 2);
static_assert(sizeof(f<int, char>(nullptr, nullptr)) == 1);
static_assert(sizeof(g<int>(List<int, int>(), nullptr, nullptr)) == 2);
static_assert(sizeof(g<int, int>(List<int, int>(), nullptr, nullptr)) == 1);
}
