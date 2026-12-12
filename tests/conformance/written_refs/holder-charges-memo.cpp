// A charge follows its holder, never its place (spec/ast.md §18.14.11,
// §18.14.12, WP-5107): memo hits. A consumer that finds a specialization, an
// alias or a satisfaction in a memo places no attempt, and reads the
// answer's bit (rule O) as a first use does, so the verdict does not depend
// on order: two consumers in both orders, an earlier use at namespace scope,
// a warm outer callee, a class formed before, the alias memo, the
// satisfaction cache, a partial selection, a default argument, a member
// function, a variable, an alias and a concept making the same call in both
// orders; then the positions of a three-level call chain formed first.
// The size twins replace `sizeof(int)` in `W` by `sizeof(long)`, which flips
// `D6`'s unrecorded base (a `noexcept` read) and with it every value below
// (`want`); the clean twin replaces `using Hold = D6;` by `D6C`, a fully
// keyed class. `PS<T, Tag>` (one specialization per case, by its tag)
// selects its partial specialization through the concept `Cw`, whose check
// reads `Hold`: in the size twins that selection is charged, so every
// consumer key below is charged in both (its value flips with the twin) and
// certified in the clean twin, at compat 19 and 22. The Rust tests
// `holder_charges_*` (crates/kiln_parse/tests/written_refs.rs) run the
// three twins and name the keys.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: holder-charges-memo.refs

template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
template <class T, T V> struct IC { static constexpr T value = V; };
struct Meta {};
struct Other {};
template <bool B, class T> struct EI {};
template <class T> struct EI<true, T> { using type = T; };
struct D6 : Pick<noexcept(W<long>()), Meta, Other>::type {};
struct D6C : Pick<__is_same(long, long), Meta, Other>::type {};
using Hold = D6;
template <class U> struct Wrap { using type = Hold; };
template <class U> concept Cw = __is_base_of(Meta, typename U::type);
constexpr int want = __is_base_of(Meta, Hold) ? 1 : 2;
template <class T, class Tag, class = void> struct PS { static constexpr int value = 2; };
template <class T, class Tag> struct PS<T, Tag, typename EI<Cw<Wrap<T>>, void>::type> {
  static constexpr int value = 1;
};

// f5_two: two aliases make the same call; the second deduction hits the memo.
struct f5_two;
template <class T> IC<int, PS<T, f5_two>::value> f5_two_f(T);
template <class T> using f5_two_A = IC<int, decltype(f5_two_f(T()))::value + 0>;
template <class T> using f5_two_A2 = IC<int, decltype(f5_two_f(T()))::value + 0>;
static_assert(f5_two_A<int>::value == want);
static_assert(f5_two_A2<int>::value == want);

// f5_two_rev: the same, the second alias used first.
struct f5_two_rev;
template <class T> IC<int, PS<T, f5_two_rev>::value> f5_two_rev_f(T);
template <class T> using f5_two_rev_A = IC<int, decltype(f5_two_rev_f(T()))::value + 0>;
template <class T> using f5_two_rev_A2 = IC<int, decltype(f5_two_rev_f(T()))::value + 0>;
static_assert(f5_two_rev_A2<int>::value == want);
static_assert(f5_two_rev_A<int>::value == want);

// f5_explicit: an earlier use at namespace scope forms the specialization.
struct f5_explicit;
template <class T> IC<int, PS<T, f5_explicit>::value> f5_explicit_f(T);
static_assert(decltype(f5_explicit_f(0))::value > 0);
template <class T> using f5_explicit_A = IC<int, decltype(f5_explicit_f(T()))::value + 0>;
static_assert(f5_explicit_A<int>::value == want);

// f5_warm_g: the outer callee is formed first, then the alias calls it.
struct f5_warm_g;
template <class T> IC<int, PS<T, f5_warm_g>::value> f5_warm_g_f(T);
template <class T> auto f5_warm_g_g(T t) -> decltype(f5_warm_g_f(t));
static_assert(decltype(f5_warm_g_g(0))::value > 0);
template <class T> using f5_warm_g_A = IC<int, decltype(f5_warm_g_g(T()))::value + 0>;
static_assert(f5_warm_g_A<int>::value == want);

// f5_class_cold / f5_class_warm: a class specialization's member typedef,
// the class formed by the alias or before it.
struct f5_class_cold;
template <class T> struct f5_class_cold_B { using type = IC<int, PS<T, f5_class_cold>::value>; };
template <class T> using f5_class_cold_A = IC<int, f5_class_cold_B<T>::type::value + 0>;
static_assert(f5_class_cold_A<int>::value == want);
struct f5_class_warm;
template <class T> struct f5_class_warm_B { using type = IC<int, PS<T, f5_class_warm>::value>; };
static_assert(f5_class_warm_B<int>::type::value > 0);
template <class T> using f5_class_warm_A = IC<int, f5_class_warm_B<T>::type::value + 0>;
static_assert(f5_class_warm_A<int>::value == want);

// f5_alias: an inner alias answered from the alias memo.
struct f5_alias;
template <class T> using f5_alias_I = IC<int, PS<T, f5_alias>::value>;
static_assert(f5_alias_I<int>::value > 0);
template <class T> using f5_alias_A = IC<int, f5_alias_I<T>::value + 0>;
static_assert(f5_alias_A<int>::value == want);

// f5_sat: a concept answered from the satisfaction cache.
struct f5_sat;
template <class T> concept f5_sat_C = PS<T, f5_sat>::value == 1;
static_assert(f5_sat_C<int> || !f5_sat_C<int>);
template <class T> using f5_sat_A = IC<int, f5_sat_C<T> ? 1 : 2>;
static_assert(f5_sat_A<int>::value == want);

// f5_partial: a partial selection made before the alias.
struct f5_partial;
static_assert(PS<int, f5_partial>::value > 0);
template <class T> using f5_partial_A = IC<int, PS<T, f5_partial>::value + 0>;
static_assert(f5_partial_A<int>::value == want);

// f5_default: a class whose default argument was evaluated before.
struct f5_default;
template <class T, int V = PS<T, f5_default>::value> struct f5_default_D {
  static constexpr int value = V;
};
static_assert(f5_default_D<int>::value > 0);
template <class T> using f5_default_A = IC<int, f5_default_D<T>::value + 0>;
static_assert(f5_default_A<int>::value == want);

// f5_memfn: a member function's declaration, the class formed before.
struct f5_memfn;
template <class T> struct f5_memfn_B { static auto get() -> IC<int, PS<T, f5_memfn>::value>; };
static_assert(decltype(f5_memfn_B<int>::get())::value > 0);
template <class T> using f5_memfn_A = IC<int, decltype(f5_memfn_B<T>::get())::value + 0>;
static_assert(f5_memfn_A<int>::value == want);

// f5_var: a variable template specialization formed before.
struct f5_var;
template <class T> IC<int, PS<T, f5_var>::value> f5_var_v;
static_assert(decltype(f5_var_v<int>)::value > 0);
template <class T> using f5_var_A = IC<int, decltype(f5_var_v<T>)::value + 0>;
static_assert(f5_var_A<int>::value == want);

// f5_mixed: an alias and a concept make the same call, the concept used
// first.
struct f5_mixed;
template <class T> IC<int, PS<T, f5_mixed>::value> f5_mixed_f(T);
template <class T> using f5_mixed_A = IC<int, decltype(f5_mixed_f(T()))::value + 0>;
template <class T> concept f5_mixed_C = decltype(f5_mixed_f(T()))::value == 1;
static_assert(f5_mixed_C<int> == (want == 1));
static_assert(f5_mixed_A<int>::value == want);

// f5_mixed_rev: the same, the alias used first.
struct f5_mixed_rev;
template <class T> IC<int, PS<T, f5_mixed_rev>::value> f5_mixed_rev_f(T);
template <class T> using f5_mixed_rev_A = IC<int, decltype(f5_mixed_rev_f(T()))::value + 0>;
template <class T> concept f5_mixed_rev_C = decltype(f5_mixed_rev_f(T()))::value == 1;
static_assert(f5_mixed_rev_A<int>::value == want);
static_assert(f5_mixed_rev_C<int> == (want == 1));

// Warm chains: `h` calls `g` calls `f`; positions of the chain are formed
// first at namespace scope, then an alias and a concept call `h`: `f`, `g`,
// `h` or the partial selection alone, the pairs `f g`, `g h`, `f h`, all
// three calls, and all four.
struct w_f;
template <class T> IC<int, PS<T, w_f>::value> w_f_f(T);
template <class T> auto w_f_g(T t) -> decltype(w_f_f(t));
template <class T> auto w_f_h(T t) -> decltype(w_f_g(t));
static_assert(decltype(w_f_f(0))::value > 0);
template <class T> using w_f_A = IC<int, decltype(w_f_h(T()))::value + 0>;
template <class T> concept w_f_C = decltype(w_f_h(T()))::value == 1;
static_assert(w_f_A<int>::value == want && w_f_C<int> == (want == 1));
struct w_g;
template <class T> IC<int, PS<T, w_g>::value> w_g_f(T);
template <class T> auto w_g_g(T t) -> decltype(w_g_f(t));
template <class T> auto w_g_h(T t) -> decltype(w_g_g(t));
static_assert(decltype(w_g_g(0))::value > 0);
template <class T> using w_g_A = IC<int, decltype(w_g_h(T()))::value + 0>;
template <class T> concept w_g_C = decltype(w_g_h(T()))::value == 1;
static_assert(w_g_A<int>::value == want && w_g_C<int> == (want == 1));
struct w_h;
template <class T> IC<int, PS<T, w_h>::value> w_h_f(T);
template <class T> auto w_h_g(T t) -> decltype(w_h_f(t));
template <class T> auto w_h_h(T t) -> decltype(w_h_g(t));
static_assert(decltype(w_h_h(0))::value > 0);
template <class T> using w_h_A = IC<int, decltype(w_h_h(T()))::value + 0>;
template <class T> concept w_h_C = decltype(w_h_h(T()))::value == 1;
static_assert(w_h_A<int>::value == want && w_h_C<int> == (want == 1));
struct w_ps;
static_assert(PS<int, w_ps>::value > 0);
template <class T> IC<int, PS<T, w_ps>::value> w_ps_f(T);
template <class T> auto w_ps_g(T t) -> decltype(w_ps_f(t));
template <class T> auto w_ps_h(T t) -> decltype(w_ps_g(t));
template <class T> using w_ps_A = IC<int, decltype(w_ps_h(T()))::value + 0>;
template <class T> concept w_ps_C = decltype(w_ps_h(T()))::value == 1;
static_assert(w_ps_A<int>::value == want && w_ps_C<int> == (want == 1));
struct w_fg;
template <class T> IC<int, PS<T, w_fg>::value> w_fg_f(T);
static_assert(decltype(w_fg_f(0))::value > 0);
template <class T> auto w_fg_g(T t) -> decltype(w_fg_f(t));
static_assert(decltype(w_fg_g(0))::value > 0);
template <class T> auto w_fg_h(T t) -> decltype(w_fg_g(t));
template <class T> using w_fg_A = IC<int, decltype(w_fg_h(T()))::value + 0>;
template <class T> concept w_fg_C = decltype(w_fg_h(T()))::value == 1;
static_assert(w_fg_A<int>::value == want && w_fg_C<int> == (want == 1));
struct w_gh;
template <class T> IC<int, PS<T, w_gh>::value> w_gh_f(T);
template <class T> auto w_gh_g(T t) -> decltype(w_gh_f(t));
static_assert(decltype(w_gh_g(0))::value > 0);
template <class T> auto w_gh_h(T t) -> decltype(w_gh_g(t));
static_assert(decltype(w_gh_h(0))::value > 0);
template <class T> using w_gh_A = IC<int, decltype(w_gh_h(T()))::value + 0>;
template <class T> concept w_gh_C = decltype(w_gh_h(T()))::value == 1;
static_assert(w_gh_A<int>::value == want && w_gh_C<int> == (want == 1));
struct w_fh;
template <class T> IC<int, PS<T, w_fh>::value> w_fh_f(T);
static_assert(decltype(w_fh_f(0))::value > 0);
template <class T> auto w_fh_g(T t) -> decltype(w_fh_f(t));
template <class T> auto w_fh_h(T t) -> decltype(w_fh_g(t));
static_assert(decltype(w_fh_h(0))::value > 0);
template <class T> using w_fh_A = IC<int, decltype(w_fh_h(T()))::value + 0>;
template <class T> concept w_fh_C = decltype(w_fh_h(T()))::value == 1;
static_assert(w_fh_A<int>::value == want && w_fh_C<int> == (want == 1));
struct w_fgh;
template <class T> IC<int, PS<T, w_fgh>::value> w_fgh_f(T);
static_assert(decltype(w_fgh_f(0))::value > 0);
template <class T> auto w_fgh_g(T t) -> decltype(w_fgh_f(t));
static_assert(decltype(w_fgh_g(0))::value > 0);
template <class T> auto w_fgh_h(T t) -> decltype(w_fgh_g(t));
static_assert(decltype(w_fgh_h(0))::value > 0);
template <class T> using w_fgh_A = IC<int, decltype(w_fgh_h(T()))::value + 0>;
template <class T> concept w_fgh_C = decltype(w_fgh_h(T()))::value == 1;
static_assert(w_fgh_A<int>::value == want && w_fgh_C<int> == (want == 1));
struct w_all;
static_assert(PS<int, w_all>::value > 0);
template <class T> IC<int, PS<T, w_all>::value> w_all_f(T);
static_assert(decltype(w_all_f(0))::value > 0);
template <class T> auto w_all_g(T t) -> decltype(w_all_f(t));
static_assert(decltype(w_all_g(0))::value > 0);
template <class T> auto w_all_h(T t) -> decltype(w_all_g(t));
static_assert(decltype(w_all_h(0))::value > 0);
template <class T> using w_all_A = IC<int, decltype(w_all_h(T()))::value + 0>;
template <class T> concept w_all_C = decltype(w_all_h(T()))::value == 1;
static_assert(w_all_A<int>::value == want && w_all_C<int> == (want == 1));
