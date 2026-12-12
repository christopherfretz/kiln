//@ std: c++20
//@ requires: clang<22
//@ args: -fkiln-dump-written-ref-spellings
//@ written-refs: subst-spelling-visit-compat19.refs

// The substitution keys of a visit-like alias chain (WP-5118, reduced from
// real code): every converted argument and every decltype type of each key
// is spelled or marked canonical-only with a reason. `get_t`'s `AsV` and
// `Tp` are defaults formed inside the substitution, `AsV` a decltype in a
// default argument, `get_t<0, Vs>...` a pack, `alt_t` an alias of a class
// member, and `visit_t` an alias of an alias.
template<class T> T &&declval();
template<bool B, class T, class F> struct conditional { using type = T; };
template<class T, class F> struct conditional<false, T, F> { using type = F; };
template<bool B, class T, class F> using conditional_t = typename conditional<B, T, F>::type;
template<class T> struct remove_reference { using type = T; };
template<class T> struct remove_reference<T &> { using type = T; };
template<class T> struct remove_reference<T &&> { using type = T; };
template<class T> using remove_reference_t = typename remove_reference<T>::type;
template<class T> constexpr bool is_lvalue_reference_v = false;
template<class T> constexpr bool is_lvalue_reference_v<T &> = true;
template<class F, class... A> struct invoke_result { using type = decltype(declval<F>()(declval<A>()...)); };
template<class F, class... A> using invoke_result_t = typename invoke_result<F, A...>::type;

template<unsigned long N, class T> struct Alt;
template<unsigned long N, class T> using alt_t = typename Alt<N, T>::type;
template<class T> T as(T);
template<unsigned long N, class V, class AsV = decltype(as(declval<V>())),
         class Tp = alt_t<N, remove_reference_t<AsV>>>
  using get_t = conditional_t<is_lvalue_reference_v<V>, Tp &, Tp &&>;
template<class F, class... Vs> using visit_t = invoke_result_t<F, get_t<0, Vs>...>;
template<class F, class... Vs> visit_t<F, Vs...> visit(F, Vs...);

template<class... T> struct Var {};
template<class T, class... R> struct Alt<0, Var<T, R...>> { using type = T; };
struct Fn { int operator()(int &) const; int operator()(int &&) const; };
Var<int, double> v;
using R = decltype(visit(Fn{}, v));
using W = visit_t<Fn, Var<int, double> &>;
