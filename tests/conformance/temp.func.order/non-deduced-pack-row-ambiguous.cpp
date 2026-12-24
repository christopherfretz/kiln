// [temp.deduct.partial]/4: with several function parameter packs in a row the
// types left for the trailing pack include those of another one, so a pair
// that does not match is no reason to prefer a template: the calls are
// ambiguous.
//@ std: c++17
//@ expect: compile-fail
//@ diag: 19:16 error "call to 'f' is ambiguous"
//@ diag: 25:16 error "call to 'g' is ambiguous"
//@ diag: 32:16 error "call to 'h' is ambiguous"
//@ diag: 39:16 error "call to 'k' is ambiguous"
//@ diag: 46:16 error "call to 'd' is ambiguous"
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
}
