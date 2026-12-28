// [temp.deduct.call]/1, [over.match.viable]/2.2: the ellipsis takes the second
// pointer, so the template is viable by the number of arguments and its
// function type is formed; an error outside the immediate context rejects the
// program (GCC alike). clang 19 and 22 drop the template and call `f(...)`.
//@ std: c++17
//@ expect: compile-fail
//@ skip(clang): drops a template with more arguments than its packs have elements
//@ diag: 13:48 error "static assertion failed"
//@ diag: 21:48 error "static assertion failed"
template <class...> struct List {};
template <class T> struct Box { using type = int; };
namespace null_pointer {
template <class T> struct Hard { static_assert(sizeof(T) == 0); using type = char; };
template <class... P> typename Hard<List<P...>>::type f(List<P...>, typename Box<P>::type *..., ...);
char (&f(...))[2];
int n = sizeof(f(List<int>(), nullptr, nullptr));
}

namespace same_type {
extern int iv;
template <class T> struct Hard { static_assert(sizeof(T) == 0); using type = char; };
template <class... P> typename Hard<List<P...>>::type f(List<P...>, typename Box<P>::type *..., ...);
char (&f(...))[2];
int n = sizeof(f(List<int>(), &iv, &iv));
}
