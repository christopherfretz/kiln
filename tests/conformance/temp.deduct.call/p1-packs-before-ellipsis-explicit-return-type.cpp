// [temp.arg.explicit]/4, [over.match.viable]/2.2: the ellipsis takes the
// arguments that are more than the elements given explicitly, or all of them
// for a pack that nothing deduces, so the function type is formed; an error
// outside the immediate context rejects the program (GCC alike). clang 19 and
// 22 drop the template and call `f(...)`.
//@ std: c++17
//@ expect: compile-fail
//@ skip(clang): drops a template with more arguments than its packs have elements
//@ diag: 16:48 error "static assertion failed"
//@ diag: 24:48 error "static assertion failed"
//@ diag: 32:48 error "static assertion failed"
template <class...> struct List {};
template <class T> struct Box { using type = int; };

namespace given_explicitly {
template <class T> struct Hard { static_assert(sizeof(T) == 0); using type = char; };
template <class... P> typename Hard<List<P...>>::type f(typename Box<P>::type *..., ...);
template <class T> char (&f(...))[2];
int n = sizeof(f<char>(nullptr, nullptr));
}

// The pack is empty.
namespace deduced_by_nothing {
template <class T> struct Hard { static_assert(sizeof(T) == 0); using type = char; };
template <class... P> typename Hard<List<P...>>::type f(typename Box<P>::type *..., ...);
char (&f(...))[2];
int n = sizeof(f(nullptr));
}

// The same, and the argument does not convert to the type of the pack.
namespace deduced_as_empty {
template <class T> struct Hard { static_assert(sizeof(T) == 0); using type = char; };
template <class... P> typename Hard<List<P...>>::type f(List<P...>, typename Box<P>::type *..., ...);
char (&f(...))[2];
int n = sizeof(f(List<>(), 1));
}
