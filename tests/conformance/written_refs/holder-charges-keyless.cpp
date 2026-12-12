// A charge follows its holder, never its place (spec/ast.md §18.14.11,
// WP-5107): keyless successful closes. A successful deduction commits no
// key; its attempts stay at a row of the deduction that called it, and the
// charge reaches the consumer through the specialization's bit (rule K at
// the function declaration's extent, rule O at the consumer), however many
// keyless deductions deep: an alias, a concept, a default argument and a
// partial specialization's pattern calling `g`, whose return type calls
// `f`; `f`'s own default, an `IC` return type, a SFINAE'd inner callee,
// explicit template arguments, three levels.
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
//@ written-refs: holder-charges-keyless.refs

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

// f3_alias: an alias calls `g`, whose successful deduction calls `f`.
struct f3_alias;
template <class T> IC<int, PS<T, f3_alias>::value> f3_alias_f(T);
template <class T> auto f3_alias_g(T t) -> decltype(f3_alias_f(t));
template <class T> using f3_alias_A = IC<int, decltype(f3_alias_g(T()))::value + 0>;
static_assert(f3_alias_A<int>::value == want);

// f3_concept: the same call in a concept.
struct f3_concept;
template <class T> IC<int, PS<T, f3_concept>::value> f3_concept_f(T);
template <class T> auto f3_concept_g(T t) -> decltype(f3_concept_f(t));
template <class T> concept f3_concept_C = decltype(f3_concept_g(T()))::value == 1;
static_assert(f3_concept_C<int> == (want == 1));

// f3_default: in a default template argument.
struct f3_default;
template <class T> IC<int, PS<T, f3_default>::value> f3_default_f(T);
template <class T> auto f3_default_g(T t) -> decltype(f3_default_f(t));
template <class T, int V = decltype(f3_default_g(T()))::value> struct f3_default_D {
  static constexpr int value = V;
};
static_assert(f3_default_D<int>::value == want);

// f3_partial: in a partial specialization's pattern.
struct f3_partial;
template <class T> IC<int, PS<T, f3_partial>::value> f3_partial_f(T);
template <class T> auto f3_partial_g(T t) -> decltype(f3_partial_f(t));
template <class T, class = void> struct f3_partial_H { static constexpr int value = 2; };
template <class T> struct f3_partial_H<T, typename EI<decltype(f3_partial_g(T()))::value == 1, void>::type> {
  static constexpr int value = 1;
};
static_assert(f3_partial_H<int>::value == want);

// f3_calleedefault: the inner callee's own default template argument.
struct f3_calleedefault;
template <class T, class R = IC<int, PS<T, f3_calleedefault>::value>> R f3_calleedefault_f(T);
template <class T> auto f3_calleedefault_g(T t) -> decltype(f3_calleedefault_f(t));
template <class T> using f3_calleedefault_A = IC<int, decltype(f3_calleedefault_g(T()))::value + 0>;
static_assert(f3_calleedefault_A<int>::value == want);

// f3_icreturn: the outer callee's return type reads the inner call's value.
struct f3_icreturn;
template <class T> IC<int, PS<T, f3_icreturn>::value> f3_icreturn_f(T);
template <class T> auto f3_icreturn_g(T t) -> IC<int, decltype(f3_icreturn_f(t))::value>;
template <class T> using f3_icreturn_A = IC<int, decltype(f3_icreturn_g(T()))::value + 0>;
static_assert(f3_icreturn_A<int>::value == want);

// f3_sfinae: the inner callee is SFINAE'd on the charged selection.
struct f3_sfinae;
template <class T> typename EI<PS<T, f3_sfinae>::value == 1, IC<int, 1>>::type f3_sfinae_f(T);
IC<int, 2> f3_sfinae_f(...);
template <class T> auto f3_sfinae_g(T t) -> decltype(f3_sfinae_f(t));
template <class T> using f3_sfinae_A = IC<int, decltype(f3_sfinae_g(T()))::value + 0>;
static_assert(f3_sfinae_A<int>::value == want);

// f3_explicit: explicit template arguments, no deduction from a call argument.
struct f3_explicit;
template <class T> IC<int, PS<T, f3_explicit>::value> f3_explicit_f();
template <class T> auto f3_explicit_g() -> decltype(f3_explicit_f<T>());
template <class T> using f3_explicit_A = IC<int, decltype(f3_explicit_g<T>())::value + 0>;
static_assert(f3_explicit_A<int>::value == want);

// f3_deep: three keyless successful deductions deep.
struct f3_deep;
template <class T> IC<int, PS<T, f3_deep>::value> f3_deep_f(T);
template <class T> auto f3_deep_g(T t) -> decltype(f3_deep_f(t));
template <class T> auto f3_deep_h(T t) -> decltype(f3_deep_g(t));
template <class T> using f3_deep_A = IC<int, decltype(f3_deep_h(T()))::value + 0>;
static_assert(f3_deep_A<int>::value == want);
