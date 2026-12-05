// [temp.deduct.type]/20, examples E, F and G as partial specializations.
//@ std: c++26
//@ expect: compile-ok
//@ strict-diags
//@ skip(clang): Clang calls the G<j> partial specializations ambiguous
//@ skip(gcc): GCC matches auto against references and selects decltype(auto) for G<j>

namespace draft_e {
template<int &> struct E;
template<class T> struct Match { static constexpr int value = 0; };
template<auto x> struct Match<E<x>> { static constexpr int value = 1; };
template<class T> struct Reference;
template<auto &x> struct Reference<E<x>> {
  static constexpr bool match = __is_same(decltype(x), int &);
};
int v;
static_assert(Match<E<v>>::value == 0);
static_assert(Reference<E<v>>::match);
}

namespace draft_f {
template<const int &> struct F;
template<class T> struct Match;
template<decltype(auto) x> struct Match<F<x>> {
  static constexpr bool match = __is_same(decltype(x), const int &);
};
int i;
static_assert(Match<F<i>>::match);
}

namespace draft_g {
template<decltype(auto) q> struct G;
template<class T> struct Match { static constexpr int value = 0; };
template<auto x> struct Match<G<x>> { static constexpr int value = 1; };
template<decltype(auto) x> struct Match<G<x>> { static constexpr int value = 2; };

template<class T> constexpr int match = 0;
template<auto x> constexpr int match<G<x>> = 1;
template<decltype(auto) x> constexpr int match<G<x>> = 2;

template<class T> constexpr bool value_only = false;
template<auto x> constexpr bool value_only<G<x>> = true;

const int j = 0;
static_assert(Match<G<(j)>>::value == 2);
static_assert(Match<G<j>>::value == 1);
static_assert(match<G<(j)>> == 2);
static_assert(match<G<j>> == 1);
static_assert(!value_only<G<(j)>>);
static_assert(value_only<G<j>>);
}

namespace mixed_primary {
template<int p, decltype(auto) q> struct Both;
template<class> struct Match;
template<auto x> struct Match<Both<x, x>> { static constexpr int value = 1; };
template<decltype(auto) x> struct Match<Both<x, x>> { static constexpr int value = 2; };
static_assert(Match<Both<1, 1>>::value == 1);
}
