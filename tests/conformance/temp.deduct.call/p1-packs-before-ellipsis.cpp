// [temp.deduct.call]/1: an ellipsis after one or several function parameter
// packs takes no argument that is one too many for them (clang). GCC gives it to
// the ellipsis and chooses the template.
//@ std: c++17
//@ expect: compile-fail
//@ diag: 22:16 error "no matching function for call to 'f'"
//@ diag: 31:16 error "no matching function for call to 'g'"
template <class...> struct List {};
template <class T> struct Box { using type = int; };
extern int iv;

// Another viable overload takes the call without a message.
namespace other_overload {
template <class... P> char f(List<P...>, typename Box<P>::type *..., typename Box<P>::type *..., ...);
char (&f(...))[2];
static_assert(sizeof(f(List<int>(), &iv, &iv)) == 1);
static_assert(sizeof(f(List<int>(), &iv, &iv, &iv)) == 2);
}

namespace no_other_overload {
template <class... P> char f(List<P...>, typename Box<P>::type *..., typename Box<P>::type *..., ...);
int n = sizeof(f(List<int>(), &iv, &iv, &iv));
}

namespace one_pack {
template <class... P> char f(List<P...>, typename Box<P>::type *..., ...);
char (&f(...))[2];
static_assert(sizeof(f(List<int>(), &iv)) == 1);
static_assert(sizeof(f(List<int>(), &iv, &iv)) == 2);
template <class... P> char g(List<P...>, typename Box<P>::type *..., ...);
int n = sizeof(g(List<int>(), &iv, &iv));
}
