// [temp.deduct.partial]/8, CWG2235: with several function parameter packs in a
// row the types left for the trailing pack include those of another one, and a
// pair that does not match counts although it deduces nothing: the calls are
// ambiguous.
//@ std: c++17
//@ expect: compile-fail
//@ diag: 21:16 error "call to 'f' is ambiguous"
//@ diag: 27:16 error "call to 'g' is ambiguous"
//@ diag: 34:16 error "call to 'h' is ambiguous"
//@ diag: 41:16 error "call to 'k' is ambiguous"
//@ diag: 48:16 error "call to 'd' is ambiguous"
//@ diag: 51:16 error "call to 'e' is ambiguous"
//@ diag: 59:16 error "call to 's' is ambiguous"
template <class...> struct List {};
template <class T> struct Box { using type = int; };
template <class> using Drop = int *;

namespace array {
template <class... P> char (&f(List<P...>, typename Box<P>::type *..., typename Box<P>::type *...))[3];
template <class... P> char (&f(List<P...>, const typename Box<P>::type *..., int (*...y)[sizeof(P)]))[4];
int n = sizeof(f(List<int>(), {}, {}));
}

namespace value {
template <class... P> char (&g(List<P...>, typename Box<P>::type *..., typename Box<P>::type *...))[3];
template <class... P> char (&g(List<P...>, P..., const typename Box<P>::type *...))[4];
int n = sizeof(g(List<int>(), {}, {}));
}

namespace null_pointer {
template <class... P> char (&h(List<P...>, typename Box<P>::type *..., const typename Box<P>::type *...))[3];
template <class... P> char (&h(List<P...>, typename Box<P>::type *..., Drop<P>...))[4];
char (&h(...))[2];
int n = sizeof(h(List<int>(), nullptr, nullptr));
}

// A template without a pack beside one with two (GCC chooses the first).
namespace no_pack {
template <class T> char k(List<T>, typename Box<T>::type *, typename Box<T>::type *);
template <class... P> char (&k(List<P...>, typename Box<P>::type *..., const typename Box<P>::type *...))[3];
int n = sizeof(k(List<int>(), nullptr, nullptr));
}

// One pack each: the pattern `const P *` is a deduced context.
namespace deduced {
template <class... P> char d(List<P...>, Drop<P>...);
template <class... P> char (&d(List<P...>, const P *...))[3];
int n = sizeof(d(List<int>(), {}));
template <class T, class... P> char e(List<P...>, T, Drop<P>...);
template <class... P> char (&e(List<P...>, int, const P *...))[3];
int m = sizeof(e(List<int>(), 1, {}));
}

// Known limit: the types are the same one by one, and the template without a
// pack would be the sensible choice (GCC; clang finds the call ambiguous).
namespace same_types {
template <class T> char s(List<T>, const typename Box<T>::type *, typename Box<T>::type *);
template <class... P> char (&s(List<P...>, const typename Box<P>::type *..., typename Box<P>::type *...))[3];
int n = sizeof(s(List<int>(), nullptr, nullptr));
}
