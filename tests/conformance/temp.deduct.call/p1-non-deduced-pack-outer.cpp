// [temp.deduct.call]/1: the pattern of a trailing function parameter pack may
// also name a pack of the enclosing class template. In a specialization that
// pack has its length already: with as many arguments, one that does not match
// is left to the conversion, as with the function template's own packs only.
//@ std: c++20
//@ expect: compile-ok
template <class...> struct List {};
template <class T, class U> struct Two { using type = int; };
template <class T, int N> struct Num { using type = int; };
template <class T, template <class> class C> struct Tmpl { using type = int; };
template <class> struct A1 {};

namespace type_pack {
template <class... Q> struct S {
  template <class... P> static char f(List<P...>, typename Two<P, Q>::type *...);
  static char (&f(...))[2];
};
static_assert(sizeof(S<int, long>::f(List<int, long>(), nullptr, 0)) == 1);
static_assert(sizeof(S<int>::f(List<int>(), {})) == 1);
}

namespace no_other_overload {
template <class... Q> struct S {
  template <class... P> static char f(List<P...>, typename Two<P, Q>::type *...);
};
static_assert(sizeof(S<int>::f(List<int>(), nullptr)) == 1);
}

namespace other_kinds {
template <int... N> struct S {
  template <class... P> static char f(List<P...>, typename Num<P, N>::type *...);
  static char (&f(...))[2];
};
template <template <class> class... C> struct U {
  template <class... P> static char f(List<P...>, typename Tmpl<P, C>::type *...);
  static char (&f(...))[2];
};
static_assert(sizeof(S<1, 2>::f(List<int, long>(), nullptr, 0)) == 1);
static_assert(sizeof(U<A1>::f(List<int>(), nullptr)) == 1);
}

namespace constructor {
template <class... Q> struct S {
  template <class... P> S(List<P...>, typename Two<P, Q>::type *...);
  S(...) = delete;
};
S<int> one(List<int>(), nullptr);
S<int, long> two(List<int, long>(), nullptr, 0);
}

namespace call_in_the_class {
template <class... Q> struct S {
  template <class... P> static char f(List<P...>, typename Two<P, Q>::type *...);
  static char (&f(...))[2];
  // The enclosing pack's elements are known in the specialization only.
  static constexpr unsigned long null() { return sizeof(f(List<int>(), nullptr)); }
  template <class... R> static constexpr unsigned long member(List<R...>) { return sizeof(f(List<R...>(), nullptr)); }
};
static_assert(S<int>::null() == 1);
static_assert(S<int>::member(List<long>()) == 1);
static_assert(S<int, long>::null() == 2);
}

// Another number of arguments than the enclosing pack has elements: the
// function type cannot be formed, so the template drops out.
namespace other_length {
template <class... Q> struct S {
  template <class... P> static char f(List<P...>, typename Two<P, Q>::type *...);
  static char (&f(...))[2];
};
static_assert(sizeof(S<int, long>::f(List<int>(), nullptr)) == 2);
static_assert(sizeof(S<int>::f(List<int, long>(), nullptr, nullptr)) == 2);
static_assert(sizeof(S<>::f(List<int>(), nullptr)) == 2);
}
