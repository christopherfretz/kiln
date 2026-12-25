// [temp.deduct.call]/1, [over.match.viable]/2.2: an ellipsis after one or
// several function parameter packs takes the arguments that are more than the
// packs have elements, if the pattern of the last one deduces nothing. The
// packs are at the end of the parameter-declaration-list. Their length comes
// from an earlier parameter or from explicit template arguments; without
// either a pack is empty (p1-packs-before-ellipsis-explicit.cpp).
//@ std: c++17
//@ expect: compile-ok
//@ skip(clang): drops a template with more arguments than its packs have elements
template <class...> struct List {};
template <class T> struct Box { using type = int; };
template <class> using Drop = int *;
template <class T> struct Hard { static_assert(sizeof(T) == 0); using type = char; };
extern int iv;
extern const char *text;

namespace one_pack {
template <class... P> char f(List<P...>, typename Box<P>::type *..., ...);
char (&f(...))[2];
static_assert(sizeof(f(List<int>(), &iv)) == 1);
static_assert(sizeof(f(List<int>(), &iv, &iv)) == 1);
static_assert(sizeof(f(List<int>(), nullptr, nullptr)) == 1);
static_assert(sizeof(f(List<int>(), nullptr, &iv, text, 1.5)) == 1);
static_assert(sizeof(f(List<>(), &iv)) == 1);
}

namespace several_packs {
template <class... P> char f(List<P...>, typename Box<P>::type *..., typename Box<P>::type *..., ...);
char (&f(...))[2];
static_assert(sizeof(f(List<int>(), &iv, &iv)) == 1);
static_assert(sizeof(f(List<int>(), &iv, &iv, &iv)) == 1);
static_assert(sizeof(f(List<int, int>(), &iv, &iv, &iv, nullptr, text)) == 1);
}

// The first pack is not last, so `P...` deduces nothing there either.
namespace first_names_parameter {
template <class... P> char f(List<P...>, P..., typename Box<P>::type *..., ...);
char (&f(...))[2];
static_assert(sizeof(f(List<>(), &iv)) == 1);
static_assert(sizeof(f(List<int>(), 1, &iv, &iv)) == 1);
}

namespace no_template_parameter {
template <class... P> char f(List<P...>, Drop<P>..., ...);
char (&f(...))[2];
static_assert(sizeof(f(List<int>(), &iv, text)) == 1);
}

namespace no_other_overload {
template <class... P> char f(List<P...>, typename Box<P>::type *..., ...);
int n = sizeof(f(List<int>(), &iv, &iv));
}

// The arguments of the packs still have to convert.
namespace no_conversion {
template <class... P> char f(List<P...>, typename Box<P>::type *..., ...);
char (&f(...))[2];
static_assert(sizeof(f(List<int>(), text, &iv)) == 2);
}

// Not viable: the return type, an error outside the immediate context, is not
// formed.
namespace too_few {
template <class... P> typename Hard<List<P...>>::type f(List<P...>, typename Box<P>::type *..., ...);
char (&f(...))[2];
static_assert(sizeof(f(List<int, int>(), &iv)) == 2);
}

namespace no_ellipsis {
template <class... P> typename Hard<List<P...>>::type f(List<P...>, typename Box<P>::type *...);
char (&f(...))[2];
static_assert(sizeof(f(List<int>(), &iv, &iv)) == 2);
}

// One argument more is a second element: inconsistent with `List<int>`.
namespace deduced_pack {
template <class... P> typename Hard<List<P...>>::type f(List<P...>, P *..., ...);
char (&f(...))[2];
static_assert(sizeof(f(List<int>(), &iv, &iv)) == 2);
}
