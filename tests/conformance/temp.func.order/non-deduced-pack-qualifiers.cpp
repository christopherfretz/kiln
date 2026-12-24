// [temp.deduct.partial]/4: a parameter that names no template parameter in a
// deduced context does not take part in partial ordering, so its
// cv-qualifiers do not make two templates ambiguous when one of them has it
// as a function parameter pack (p1-non-deduced-pack-conversion.cpp).
//@ std: c++17
//@ expect: compile-ok
template <class...> struct List {};
template <class T> struct Box { using type = int; };

namespace const_pack {
template <class T> char f(List<T>, typename Box<T>::type *);
template <class... P> char (&f(List<P...>, const typename Box<P>::type *...))[2];
static_assert(sizeof(f(List<int>(), nullptr)) == 1);
static_assert(sizeof(f(List<int>(), 0)) == 1);
static_assert(sizeof(f(List<int, int>(), nullptr, nullptr)) == 2);
}

namespace volatile_pack {
template <class T> char f(List<T>, typename Box<T>::type *);
template <class... P> char (&f(List<P...>, volatile typename Box<P>::type *...))[2];
static_assert(sizeof(f(List<int>(), nullptr)) == 1);
static_assert(sizeof(f(List<int>(), 0)) == 1);
static_assert(sizeof(f(List<int, int>(), nullptr, nullptr)) == 2);
}

namespace const_single {
template <class T> char f(List<T>, const typename Box<T>::type *);
template <class... P> char (&f(List<P...>, typename Box<P>::type *...))[2];
static_assert(sizeof(f(List<int>(), nullptr)) == 1);
static_assert(sizeof(f(List<int>(), 0)) == 1);
static_assert(sizeof(f(List<int, int>(), nullptr, nullptr)) == 2);
}

// A reference and `const void *`: neither names a template parameter.
namespace reference_pack {
template <class... P> char f(List<P...>, typename Box<P>::type *const &...);
template <class... P> char (&f(List<P...>, const void *))[2];
static_assert(sizeof(f(List<int>(), {})) == 2);
}

// Two packs that do not match: the types are used in one direction only.
namespace array_pack {
template <class... P> char e(List<P...>, int (*...x)[sizeof(P)]);
template <class... P> char (&e(List<P...>, typename Box<P>::type *...))[3];
static_assert(sizeof(e(List<int>(), nullptr)) == 1);
}
