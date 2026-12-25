// [temp.deduct.call]/1, [temp.deduct.type]/4: calls in which one function
// parameter pack of several, a pack of the enclosing class template or a
// parameter between two packs decides that the number of arguments is wrong or
// not known. The template drops out before its function type is formed: `Hard`
// would be an error outside the immediate context.
//@ std: c++17
//@ expect: compile-ok
template <class...> struct List {};
template <class T> struct Box { using type = int; };
template <class, class> struct Box2 { using type = int; };
template <class, class> struct Pair {};
template <class T> struct Hard { static_assert(sizeof(T) == 0); using type = char; };

// `Q` has two elements, `P` one.
namespace outer_pack_before_ellipsis {
template <class... Q> struct S {
  template <class... P> static typename Hard<List<P...>>::type f(List<P...>, typename Box2<P, Q>::type *..., ...);
  static char (&f(...))[2];
};
static_assert(sizeof(S<int, long>::f(List<int>(), nullptr, nullptr)) == 2);
}

// `List<Q...>` deduces: the second argument is not left to the ellipsis.
namespace expansion_deduces {
template <class... P, class... Q> char f(List<P...>, Pair<typename Box<P>::type, List<Q...>> *..., ...);
char (&f(...))[2];
static_assert(sizeof(f(List<int>(), (Pair<int, List<char>> *)nullptr, (Pair<int, List<long>> *)nullptr)) == 2);
}

// The first of two packs has the length of `Q`, 1, and `P` is empty.
namespace outer_pack_in_a_row {
template <class... Q> struct S {
  template <class... P>
  static typename Hard<List<P...>>::type f(List<P...>, typename Box2<P, Q>::type *..., typename Box<P>::type *..., ...);
  static char (&f(...))[2];
};
static_assert(sizeof(S<char>::f(List<>(), nullptr)) == 2);
template <class... Q> struct T {
  template <class... P>
  static typename Hard<List<P...>>::type f(List<P...>, typename Box2<P, Q>::type *..., typename Box<P>::type *...);
  static char (&f(...))[2];
};
static_assert(sizeof(T<char>::f(List<>(), nullptr)) == 2);
}

// The last pack is matched also if it names a pack of the class.
namespace outer_pack_last {
template <class... Q> struct S {
  template <class... P> static typename Hard<List<P...>>::type f(List<P...>, typename Box<P>::type *..., Pair<P, Q> *...);
  static char (&f(...))[2];
};
static_assert(sizeof(S<int>::f(List<int>(), nullptr, (Pair<char, int> *)nullptr)) == 2);
}

// A parameter that is no pack stands between two packs.
namespace parameter_between {
template <class... P>
typename Hard<List<P...>>::type f(List<P...>, typename Box<P>::type *..., int, typename Box<P>::type *..., ...);
char (&f(...))[2];
static_assert(sizeof(f(List<>(), 1, nullptr, nullptr)) == 2);
}
