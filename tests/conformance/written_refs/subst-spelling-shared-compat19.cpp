//@ std: c++20
//@ requires: clang<22
//@ args: -fkiln-dump-written-ref-spellings
//@ written-refs: subst-spelling-shared-compat19.refs

// Two aliases share one default-argument key (WP-5118, reduced from real
// code): `visit1_t` and `visit2_t` both convert `get_t<0, Pack>...`, whose
// `Tp` default (after the decltype default `AsV`) is one canonical key,
// recorded with the sugar of whichever alias's definition formed it first.
// That key is not `order-dependent` (WP-5693): the other alias spells it
// with another parameter name only. At clang 22 each alias's root decltype is written from its
// own root as built; at clang 19 (subst-spelling-shared-compat19.cpp,
// aliases substituted with canonical arguments) the first alias borrows it
// from the shared key, whose record names only its own parameters, and the
// second gets `canonical-only:shared-delegation` rather than a form naming
// the first alias's parameters. Namespace `a` defines `visit1_t` first,
// namespace `b` `visit2_t` first.
template<class T> T &&declval();
template<bool B, class T, class F> struct conditional { using type = T; };
template<class T, class F> struct conditional<false, T, F> { using type = F; };
template<bool B, class T, class F> using conditional_t = typename conditional<B, T, F>::type;
template<class F, class... A> struct invoke_result { using type = decltype(declval<F>()(declval<A>()...)); };
template<class F, class... A> using invoke_result_t = typename invoke_result<F, A...>::type;
template<class T> T as(T);
template<unsigned long N, class T> struct Alt;
template<unsigned long N, class T> using alt_t = typename Alt<N, T>::type;
template<class T> constexpr bool is_lvalue_reference_v = false;

namespace a {
template<unsigned long N, class V, class AsV = decltype(as(declval<V>())), class Tp = alt_t<N, AsV>>
  using get_t = conditional_t<is_lvalue_reference_v<V>, Tp &, Tp &&>;
template<class F, class... Qs> using visit1_t = invoke_result_t<F, get_t<0, Qs>...>;
template<class G, class... Ws> using visit2_t = invoke_result_t<G, get_t<0, Ws>...>;
template<class F, class... Qs> visit1_t<F, Qs...> visit1(F, Qs...);
template<class G, class... Ws> visit2_t<G, Ws...> visit2(G, Ws...);
}

namespace b {
template<unsigned long N, class V, class AsV = decltype(as(declval<V>())), class Tp = alt_t<N, AsV>>
  using get_t = conditional_t<is_lvalue_reference_v<V>, Tp &, Tp &&>;
template<class G, class... Ws> using visit2_t = invoke_result_t<G, get_t<0, Ws>...>;
template<class F, class... Qs> using visit1_t = invoke_result_t<F, get_t<0, Qs>...>;
template<class F, class... Qs> visit1_t<F, Qs...> visit1(F, Qs...);
template<class G, class... Ws> visit2_t<G, Ws...> visit2(G, Ws...);
}
