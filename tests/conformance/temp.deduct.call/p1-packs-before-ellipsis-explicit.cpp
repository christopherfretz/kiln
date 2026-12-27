// [temp.arg.explicit]/4, [temp.deduct.call]/1, [over.match.viable]/2.2: a pack
// that no parameter deduces has the elements given explicitly, none if there
// are none. An ellipsis after it takes the arguments that are more.
//@ std: c++17
//@ expect: compile-ok
//@ skip(clang): drops a template with more arguments than its packs have elements
template <class...> struct List {};
template <class T> struct Box { using type = int; };
template <int> struct IntBox { using type = int; };
extern int iv;

namespace free_function {
template <class... P> char f(typename Box<P>::type *..., ...);
static_assert(sizeof(f<char>(&iv, &iv)) == 1);
static_assert(sizeof(f<char>(nullptr, nullptr)) == 1);
static_assert(sizeof(f<char, int>(&iv, &iv, &iv)) == 1);
static_assert(sizeof(f(&iv)) == 1);
static_assert(sizeof(f(nullptr)) == 1);
static_assert(sizeof(f<>(1, 2.5)) == 1);
template <class... P> char g(List<P...>, typename Box<P>::type *..., ...);
static_assert(sizeof(g<char, int>(List<char, int>(), &iv, &iv, &iv)) == 1);
}

// The list extends the pack that was given in part. GCC does not extend it in
// a function with an ellipsis and rejects both calls; clang rejects the second.
namespace pack_given_in_part {
template <class... P> char f(List<P...>, typename Box<P>::type *..., ...);
static_assert(sizeof(f<char>(List<char, int>(), &iv, &iv)) == 1);
static_assert(sizeof(f<char>(List<char, int>(), &iv, &iv, &iv)) == 1);
}

// Another function was called without a message.
namespace silent {
template <class... P> char h(typename Box<P>::type *..., ...);
template <class T> char (&h(...))[2];
static_assert(sizeof(h<char>(&iv, &iv)) == 1);
template <class... P> char k(int *, typename Box<P>::type *..., ...);
char (&k(...))[2];
static_assert(sizeof(k(&iv, &iv)) == 1);
}

namespace members {
struct S {
  template <class... P> S(typename Box<P>::type *..., ...);
  template <class... P> static char f(typename Box<P>::type *..., ...);
  template <class... P> char operator()(typename Box<P>::type *..., ...);
};
S s(&iv);
static_assert(sizeof(S::f<char>(&iv, &iv)) == 1);
static_assert(sizeof(S::f(&iv)) == 1);
static_assert(sizeof(s(&iv)) == 1);
static_assert(sizeof(s.operator()<char>(&iv, &iv)) == 1);
}

namespace pack_of_values {
template <int... N> char f(typename IntBox<N>::type *..., ...);
static_assert(sizeof(f<3>(&iv, &iv)) == 1);
static_assert(sizeof(f(&iv)) == 1);
}

namespace several_packs {
template <class... P> char f(typename Box<P>::type *..., typename Box<P>::type *..., ...);
static_assert(sizeof(f<char>(&iv, &iv, &iv)) == 1);
static_assert(sizeof(f<char>(nullptr, nullptr, nullptr)) == 1);
static_assert(sizeof(f(&iv)) == 1);
}

// The arguments of the packs still have to convert.
namespace no_conversion {
template <class... P> char f(typename Box<P>::type *..., ...);
template <class T> char (&f(...))[2];
static_assert(sizeof(f<char>(1, &iv)) == 2);
}

// One argument more is a second element, so the pack is not known to be `char`
// alone.
namespace deduced_pack {
template <class... P> char f(P *..., ...);
static_assert(sizeof(f<int>(&iv, &iv)) == 1);
template <class... P> int g(typename Box<P>::type *..., P *...);
static_assert(sizeof(g<int>(&iv, &iv)) == sizeof(int));
}
