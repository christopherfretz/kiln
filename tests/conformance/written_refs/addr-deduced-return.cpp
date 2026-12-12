// The address of a function template specialization taken in an alias
// template (spec/ast.md §18.14.11, WP-5126), reduced from real code: through
// a target type `R (*)(A)` or `R (C::*)(A)` ([temp.deduct.funcaddr]) and
// without one, of a template with a written return type (`x_addr*p`), with
// `auto` and `decltype(auto)`, through an overload set of two templates or
// of a template and a non-template, and of static and non-static member
// templates. A specialization with an undeduced placeholder return type
// keeps `&f<T>` an overload set after substitution (WP-4841); that one
// substitution is one reach of the entry, credited once its use resolves
// the set, so the alias key verifies. `PS<T, Tag>` (one specialization per
// case, by its tag) selects its partial specialization through the concept
// `Cw`, whose check reads `Hold`, a class with an unrecorded base (a
// `noexcept` read): every key below is charged. The clean twin (`Hold`
// names the fully keyed `D6C`) certifies the written-return forms; a
// deduced return type is charged there too (the body is an on-demand part,
// a known limit, WP-5105). The Rust test `addr_deduced_return_twins`
// (crates/kiln_parse/tests/written_refs.rs) runs both twins at compat 19
// and 22 under the verifier.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: addr-deduced-return.refs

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
// x_addr_auto: the address of a function template specialization whose
// return type is deduced from its body.

// x_addr: a written return type, through a target type.
struct x_addr;
template <class T> IC<int, PS<T, x_addr>::value> x_addr_f(T);
template <class R, class A> R x_addr_ret(R (*)(A));
template <class T> using x_addr_A = IC<int, decltype(x_addr_ret(&x_addr_f<T>))::value + 0>;
static_assert(x_addr_A<int>::value == want);

// x_addr_auto: an `auto` return type, through a target type (the repro).
struct x_addr_auto;
template <class T> auto x_addr_auto_f(T) { return IC<int, PS<T, x_addr_auto>::value>(); }
template <class R, class A> R x_addr_auto_ret(R (*)(A));
template <class T> using x_addr_auto_A = IC<int, decltype(x_addr_auto_ret(&x_addr_auto_f<T>))::value + 0>;
static_assert(x_addr_auto_A<int>::value == want);

// x_addr_dauto: a `decltype(auto)` return type.
struct x_addr_dauto;
template <class T> decltype(auto) x_addr_dauto_f(T) { return IC<int, PS<T, x_addr_dauto>::value>(); }
template <class R, class A> R x_addr_dauto_ret(R (*)(A));
template <class T> using x_addr_dauto_A = IC<int, decltype(x_addr_dauto_ret(&x_addr_dauto_f<T>))::value + 0>;
static_assert(x_addr_dauto_A<int>::value == want);

// x_addr_warm: an `auto` return type deduced before the alias (rule O).
struct x_addr_warm;
template <class T> auto x_addr_warm_f(T) { return IC<int, PS<T, x_addr_warm>::value>(); }
using x_addr_warm_W = decltype(x_addr_warm_f(0));
template <class R, class A> R x_addr_warm_ret(R (*)(A));
template <class T> using x_addr_warm_A = IC<int, decltype(x_addr_warm_ret(&x_addr_warm_f<T>))::value + 0>;
static_assert(x_addr_warm_A<int>::value == want);

// x_addr_ovt: an overload set of two templates, `auto`.
struct x_addr_ovt;
template <class T> auto x_addr_ovt_f(T) { return IC<int, PS<T, x_addr_ovt>::value>(); }
template <int N> auto x_addr_ovt_f(int) { return IC<int, N>(); }
template <class R, class A> R x_addr_ovt_ret(R (*)(A));
template <class T> using x_addr_ovt_A = IC<int, decltype(x_addr_ovt_ret(&x_addr_ovt_f<T>))::value + 0>;
static_assert(x_addr_ovt_A<int>::value == want);

// x_addr_ovtp: an overload set of two templates, written return types.
struct x_addr_ovtp;
template <class T> IC<int, PS<T, x_addr_ovtp>::value> x_addr_ovtp_f(T);
template <int N> IC<int, N> x_addr_ovtp_f(int);
template <class R, class A> R x_addr_ovtp_ret(R (*)(A));
template <class T> using x_addr_ovtp_A = IC<int, decltype(x_addr_ovtp_ret(&x_addr_ovtp_f<T>))::value + 0>;
static_assert(x_addr_ovtp_A<int>::value == want);

// x_addr_ovn: a template and a non-template, `auto`, without a target.
struct x_addr_ovn;
template <class T> auto x_addr_ovn_f(T) { return IC<int, PS<T, x_addr_ovn>::value>(); }
IC<int, 3> x_addr_ovn_f(long);
template <class P> struct x_addr_ovn_R;
template <class R, class A> struct x_addr_ovn_R<R (*)(A)> { using type = R; };
template <class T> using x_addr_ovn_A = IC<int, x_addr_ovn_R<decltype(&x_addr_ovn_f<T>)>::type::value + 0>;
static_assert(x_addr_ovn_A<int>::value == want);

// x_addr_nt: an `auto` return type without a target (a partial specialization reads the type).
struct x_addr_nt;
template <class T> auto x_addr_nt_f(T) { return IC<int, PS<T, x_addr_nt>::value>(); }
template <class P> struct x_addr_nt_R;
template <class R, class A> struct x_addr_nt_R<R (*)(A)> { using type = R; };
template <class T> using x_addr_nt_A = IC<int, x_addr_nt_R<decltype(&x_addr_nt_f<T>)>::type::value + 0>;
static_assert(x_addr_nt_A<int>::value == want);

// x_addr_ntp: a written return type without a target.
struct x_addr_ntp;
template <class T> IC<int, PS<T, x_addr_ntp>::value> x_addr_ntp_f(T);
template <class P> struct x_addr_ntp_R;
template <class R, class A> struct x_addr_ntp_R<R (*)(A)> { using type = R; };
template <class T> using x_addr_ntp_A = IC<int, x_addr_ntp_R<decltype(&x_addr_ntp_f<T>)>::type::value + 0>;
static_assert(x_addr_ntp_A<int>::value == want);

// x_addr_ms: a static member template, `auto`.
struct x_addr_ms;
struct x_addr_ms_S { template <class T> static auto f(T) { return IC<int, PS<T, x_addr_ms>::value>(); } };
template <class R, class A> R x_addr_ms_ret(R (*)(A));
template <class T> using x_addr_ms_A = IC<int, decltype(x_addr_ms_ret(&x_addr_ms_S::f<T>))::value + 0>;
static_assert(x_addr_ms_A<int>::value == want);

// x_addr_msp: a static member template, a written return type.
struct x_addr_msp;
struct x_addr_msp_S { template <class T> static IC<int, PS<T, x_addr_msp>::value> f(T); };
template <class R, class A> R x_addr_msp_ret(R (*)(A));
template <class T> using x_addr_msp_A = IC<int, decltype(x_addr_msp_ret(&x_addr_msp_S::f<T>))::value + 0>;
static_assert(x_addr_msp_A<int>::value == want);

// x_addr_mf: a non-static member template, `auto`, through `R (C::*)(A)`.
struct x_addr_mf;
struct x_addr_mf_S { template <class T> auto f(T) { return IC<int, PS<T, x_addr_mf>::value>(); } };
template <class R, class C, class A> R x_addr_mf_ret(R (C::*)(A));
template <class T> using x_addr_mf_A = IC<int, decltype(x_addr_mf_ret(&x_addr_mf_S::f<T>))::value + 0>;
static_assert(x_addr_mf_A<int>::value == want);

// x_addr_mfp: a non-static member template, a written return type.
struct x_addr_mfp;
struct x_addr_mfp_S { template <class T> IC<int, PS<T, x_addr_mfp>::value> f(T); };
template <class R, class C, class A> R x_addr_mfp_ret(R (C::*)(A));
template <class T> using x_addr_mfp_A = IC<int, decltype(x_addr_mfp_ret(&x_addr_mfp_S::f<T>))::value + 0>;
static_assert(x_addr_mfp_A<int>::value == want);

// x_addr_mcs: a static member template of a dependent class, `auto`.
struct x_addr_mcs;
template <class U> struct x_addr_mcs_S { template <class T> static auto f(T) { return IC<int, PS<T, x_addr_mcs>::value>(); } };
template <class R, class A> R x_addr_mcs_ret(R (*)(A));
template <class T> using x_addr_mcs_A = IC<int, decltype(x_addr_mcs_ret(&x_addr_mcs_S<T>::template f<T>))::value + 0>;
static_assert(x_addr_mcs_A<int>::value == want);

// x_addr_mc: a non-static member template of a dependent class, `auto`.
struct x_addr_mc;
template <class U> struct x_addr_mc_S { template <class T> auto f(T) { return IC<int, PS<T, x_addr_mc>::value>(); } };
template <class R, class C, class A> R x_addr_mc_ret(R (C::*)(A));
template <class T> using x_addr_mc_A = IC<int, decltype(x_addr_mc_ret(&x_addr_mc_S<T>::template f<T>))::value + 0>;
static_assert(x_addr_mc_A<int>::value == want);

// x_addr_ovs: an overload set of two templates with written return types
// that stays a set after substitution (both viable for T = int), resolved
// by the target type's parameter.
struct x_addr_ovs;
template <class T> IC<int, PS<T, x_addr_ovs>::value> x_addr_ovs_f(T);
template <class T> IC<int, 9> x_addr_ovs_f(T*);
template <class R> R x_addr_ovs_ret(R (*)(int));
template <class T> using x_addr_ovs_A = IC<int, decltype(x_addr_ovs_ret(&x_addr_ovs_f<T>))::value + 0>;
static_assert(x_addr_ovs_A<int>::value == want);

// x_addr_ovsm: the same set of non-static member templates, through `R (C::*)(int)`.
struct x_addr_ovsm;
struct x_addr_ovsm_S {
  template <class T> IC<int, PS<T, x_addr_ovsm>::value> f(T);
  template <class T> IC<int, 9> f(T*);
};
template <class R, class C> R x_addr_ovsm_ret(R (C::*)(int));
template <class T> using x_addr_ovsm_A = IC<int, decltype(x_addr_ovsm_ret(&x_addr_ovsm_S::f<T>))::value + 0>;
static_assert(x_addr_ovsm_A<int>::value == want);

// x_addr_ovsc: the same set resolved by a `static_cast` to a function pointer type.
struct x_addr_ovsc;
template <class T> IC<int, PS<T, x_addr_ovsc>::value> x_addr_ovsc_f(T);
template <class T> IC<int, 9> x_addr_ovsc_f(T*);
template <class R> R x_addr_ovsc_ret(R (*)(int));
template <class T>
using x_addr_ovsc_A =
    IC<int, decltype(x_addr_ovsc_ret(static_cast<IC<int, PS<T, x_addr_ovsc>::value> (*)(int)>(&x_addr_ovsc_f<T>)))::value + 0>;
static_assert(x_addr_ovsc_A<int>::value == want);
