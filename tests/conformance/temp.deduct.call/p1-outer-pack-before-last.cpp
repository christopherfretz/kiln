// [temp.deduct.type]/5.10: a function parameter pack that is not the last
// parameter is not deduced from its arguments. If it also names a pack of the
// enclosing class template, an argument that does not match leaves the
// template in: its return type is formed, and an error in it is an error.
//@ std: c++17
//@ expect: compile-fail
//@ diag: 12:48 error "static assertion failed"
template <class...> struct List {};
template <class A, class B> struct Pair {};
template <class T> struct Box { using type = int; };
template <class A, class B> struct Two { using type = int; };
template <class T> struct Hard { static_assert(sizeof(T) == 0, "hard"); using type = char; };

namespace return_type_with_an_error {
template <class... Q> struct S {
  template <class... P> static typename Hard<List<P...>>::type f(List<P...>, Pair<P, Q> *..., typename Box<P>::type *...);
  static char (&f(...))[2];
};
int n = sizeof(S<long>::f(List<int>(), (int *)nullptr, (int *)nullptr));
}

// The same with a return type without an error: no conversion for the first
// argument, so the other function is called.
namespace return_type_without {
template <class... Q> struct S {
  template <class... P> static char f(List<P...>, Pair<P, Q> *..., typename Box<P>::type *...);
  static char (&f(...))[2];
};
static_assert(sizeof(S<long>::f(List<int>(), (int *)nullptr, (int *)nullptr)) == 2);
static_assert(sizeof(S<long>::f(List<int>(), 1, (int *)nullptr)) == 2);
static_assert(sizeof(S<long>::f(List<int>(), nullptr, nullptr)) == 1);
static_assert(sizeof(S<long>::f(List<int>(), (Pair<int, long> *)nullptr, nullptr)) == 1);
}

namespace nothing_to_deduce {
template <class... Q> struct S {
  template <class... P> static char f(List<P...>, typename Two<P, Q>::type *..., typename Box<P>::type *...);
  static char (&f(...))[2];
};
static_assert(sizeof(S<long>::f(List<int>(), nullptr, nullptr)) == 1);
}
