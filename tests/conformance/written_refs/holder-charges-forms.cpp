// A charge follows its holder, never its place (spec/ast.md §18.14.11,
// WP-5107): further forms. Requires-expressions and requires-clauses,
// member template deduction, an operator, a conversion function, a
// deduction guide, default arguments of functions and classes, an overload
// set, a constrained partial specialization, recursion, CRTP, builtin traits
// over constructors, ADL, a template template parameter, two callers, a
// failed deduction made first, member alias templates, friends, packs, an
// explicit instantiation, an abbreviated function template, the first
// use made by a `sizeof`, a non-dependent use or a static assertion in a
// class, an address-of, a deduction guide formed first, and traits over a
// constructor SFINAE'd in a parameter type. The last section's forms (a
// variable template's initializer, a constexpr body, a deduced return type,
// a local class, a class's size, an enumerator, a lambda) are charged in
// the clean twin too (a known limit, WP-5105).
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
//@ written-refs: holder-charges-forms.refs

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

// x_requires_type: a requires-expression's type requirement in an alias.
struct x_requires_type;
template <class T> concept x_requires_type_C = requires { typename EI<PS<T, x_requires_type>::value == 1, int>::type; };
template <class T> using x_requires_type_A = IC<int, x_requires_type_C<T> ? 1 : 2>;
static_assert(x_requires_type_A<int>::value == want);

// x_memtmpl: a member function template's deduction through an object.
struct x_memtmpl;
template <class T> struct x_memtmpl_B {
  template <class U> auto get(U) -> IC<int, PS<U, x_memtmpl>::value>;
};
template <class T> using x_memtmpl_A = IC<int, decltype(x_memtmpl_B<T>().get(T()))::value + 0>;
static_assert(x_memtmpl_A<int>::value == want);

// x_oper: an operator function template found for an expression.
struct x_oper;
template <class T> struct x_oper_S {};
template <class T> IC<int, PS<T, x_oper>::value> operator+(x_oper_S<T>, x_oper_S<T>);
template <class T> using x_oper_A = IC<int, decltype(x_oper_S<T>() + x_oper_S<T>())::value + 0>;
static_assert(x_oper_A<int>::value == want);

// x_conv: a conversion function's declared type.
struct x_conv;
template <class T> struct x_conv_S { operator IC<int, PS<T, x_conv>::value>() const; };
template <class T> IC<int, 1> x_conv_pick(IC<int, 1>);
template <class T> IC<int, 2> x_conv_pick(IC<int, 2>);
template <class T> using x_conv_A = IC<int, decltype(x_conv_pick<T>(x_conv_S<T>()))::value + 0>;
static_assert(x_conv_A<int>::value == want);

// c_req: a requires-clause selects one of two overloads.
struct c_req;
template <class T> requires (PS<T, c_req>::value == 1) IC<int, 1> c_req_f(T);
template <class T> requires (PS<T, c_req>::value != 1) IC<int, 2> c_req_f(T);
template <class T> using c_req_A = IC<int, decltype(c_req_f(T()))::value + 0>;
static_assert(c_req_A<int>::value == want);

// c_req_call: the same, one keyless deduction further.
struct c_req_call;
template <class T> requires (PS<T, c_req_call>::value == 1) IC<int, 1> c_req_call_f(T);
template <class T> requires (PS<T, c_req_call>::value != 1) IC<int, 2> c_req_call_f(T);
template <class T> auto c_req_call_g(T t) -> decltype(c_req_call_f(t));
template <class T> using c_req_call_A = IC<int, decltype(c_req_call_g(T()))::value + 0>;
static_assert(c_req_call_A<int>::value == want);

// d_fndefault: a function template's default template argument.
struct d_fndefault;
template <class T, int V = PS<T, d_fndefault>::value> IC<int, V> d_fndefault_f(T);
template <class T> using d_fndefault_A = IC<int, decltype(d_fndefault_f(T()))::value + 0>;
static_assert(d_fndefault_A<int>::value == want);

// d_clsdefault_entity: a class template's default argument read through a
// member of another class specialization.
struct d_clsdefault_entity;
template <class T, int V = PS<T, d_clsdefault_entity>::value> struct d_clsdefault_entity_D {
  static constexpr int value = V;
};
template <class T> struct d_clsdefault_entity_B { using type = d_clsdefault_entity_D<T>; };
template <class T> using d_clsdefault_entity_A = IC<int, d_clsdefault_entity_B<T>::type::value + 0>;
static_assert(d_clsdefault_entity_A<int>::value == want);

// s_over: an overload set whose second candidate is SFINAE'd on the charged
// selection.
struct s_over;
template <class T> typename EI<PS<T, s_over>::value == 1, IC<int, 1>>::type s_over_f(T, int);
template <class T> IC<int, 2> s_over_f(T, long);
template <class T> using s_over_A = IC<int, decltype(s_over_f(T(), 0))::value + 0>;
static_assert(s_over_A<int>::value == want);

// q_cpartial: a constrained partial specialization whose constraint is the
// charged concept.
struct q_cpartial;
template <class T, class Tag> struct q_cpartial_Q { static constexpr int value = 2; };
template <class T> requires Cw<Wrap<T>> struct q_cpartial_Q<T, q_cpartial> { static constexpr int value = 1; };
template <class T> using q_cpartial_A = IC<int, q_cpartial_Q<T, q_cpartial>::value + 0>;
static_assert(q_cpartial_A<int>::value == want);

// v_partial_entity: a partial selection made in a class specialization's
// member, read by the alias.
struct v_partial_entity;
template <class T> struct v_partial_entity_B { static constexpr bool b = sizeof(PS<T, v_partial_entity>) > 0; using type = PS<T, v_partial_entity>; };
template <class T> using v_partial_entity_A = IC<int, v_partial_entity_B<T>::type::value + 0>;
static_assert(v_partial_entity_A<int>::value == want);

// r_rec: a recursive class template whose base case selects the partial.
struct r_rec;
template <class T, int N> struct r_rec_R { using type = typename r_rec_R<T, N - 1>::type; };
template <class T> struct r_rec_R<T, 0> { using type = IC<int, PS<T, r_rec>::value>; };
template <class T> using r_rec_A = IC<int, r_rec_R<T, 3>::type::value + 0>;
static_assert(r_rec_A<int>::value == want);

// p_crtp: a CRTP base's member function template reads the derived class's
// member typedef once the derived class is complete.
struct p_crtp;
template <class D> struct p_crtp_Base {
  template <class X = D> static auto get() -> typename X::type;
};
template <class T> struct p_crtp_D : p_crtp_Base<p_crtp_D<T>> { using type = IC<int, PS<T, p_crtp>::value>; };
template <class T> using p_crtp_A = IC<int, decltype(p_crtp_D<T>::get())::value + 0>;
static_assert(p_crtp_A<int>::value == want);

// t_ctor_trait: a builtin trait runs overload resolution over a constructor
// template constrained by the charged selection.
struct t_ctor_trait;
template <class T> struct t_ctor_trait_S {
  template <class U, class = typename EI<PS<U, t_ctor_trait>::value == 1, void>::type> t_ctor_trait_S(U);
};
template <class T> using t_ctor_trait_A = IC<int, __is_constructible(t_ctor_trait_S<T>, T) ? 1 : 2>;
static_assert(t_ctor_trait_A<int>::value == want);

// t_adl: a call found by argument-dependent lookup.
struct t_adl;
namespace t_adl_ns {
template <class T> struct S {};
template <class T> IC<int, PS<T, t_adl>::value> f(S<T>);
}
template <class T> using t_adl_A = IC<int, decltype(f(t_adl_ns::S<T>()))::value + 0>;
static_assert(t_adl_A<int>::value == want);

// t_ttp: a template template parameter instantiated with the charged class.
struct t_ttp;
template <template <class, class, class> class TT, class T> struct t_ttp_U { using type = TT<T, t_ttp, void>; };
template <class T> using t_ttp_A = IC<int, t_ttp_U<PS, T>::type::value + 0>;
static_assert(t_ttp_A<int>::value == want);

// t_two: two different callers of the same callee, in a concept and in a
// default argument.
struct t_two;
template <class T> IC<int, PS<T, t_two>::value> t_two_f(T);
template <class T> concept t_two_C = decltype(t_two_f(T()))::value == 1;
template <class T, int V = decltype(t_two_f(T()))::value> struct t_two_D { static constexpr int value = V; };
static_assert(t_two_C<int> == (want == 1) && t_two_D<int>::value == want);

// t_failed_warm: a failed deduction of the callee is made first.
struct t_failed_warm;
template <class T> IC<int, PS<T, t_failed_warm>::value> t_failed_warm_f(T, typename T::nope = 0);
IC<int, 3> t_failed_warm_f(...);
static_assert(decltype(t_failed_warm_f(0))::value == 3);
template <class T> IC<int, PS<T, t_failed_warm>::value> t_failed_warm_g(T);
template <class T> using t_failed_warm_A = IC<int, decltype(t_failed_warm_g(T()))::value + 0>;
static_assert(t_failed_warm_A<int>::value == want);

// m_memalias: a member alias template.
struct m_memalias;
template <class T> struct m_memalias_B { template <class U> using M = IC<int, PS<U, m_memalias>::value>; };
template <class T> using m_memalias_A = IC<int, m_memalias_B<T>::template M<T>::value + 0>;
static_assert(m_memalias_A<int>::value == want);

// m_friend: a friend function defined in a class specialization, found by ADL.
struct m_friend;
template <class T> struct m_friend_S {
  friend auto m_friend_get(m_friend_S) -> IC<int, PS<T, m_friend>::value> { return {}; }
};
template <class T> using m_friend_A = IC<int, decltype(m_friend_get(m_friend_S<T>()))::value + 0>;
static_assert(m_friend_A<int>::value == want);

// m_pack: a pack expansion over the charged selection.
struct m_pack;
template <class... T> IC<int, (PS<T, m_pack>::value + ...)> m_pack_f(T...);
template <class T> using m_pack_A = IC<int, decltype(m_pack_f(T()))::value + 0>;
static_assert(m_pack_A<int>::value == want);

// m_explicit_inst: an explicit instantiation formed the class first.
struct m_explicit_inst;
template <class T> struct m_explicit_inst_B { using type = IC<int, PS<T, m_explicit_inst>::value>; };
template struct m_explicit_inst_B<int>;
template <class T> using m_explicit_inst_A = IC<int, m_explicit_inst_B<T>::type::value + 0>;
static_assert(m_explicit_inst_A<int>::value == want);

// u_sizeof_first: the class is completed by a `sizeof` before the alias.
struct u_sizeof_first;
template <class T> struct u_sizeof_first_B { using type = IC<int, PS<T, u_sizeof_first>::value>; };
static_assert(sizeof(u_sizeof_first_B<int>) > 0);
template <class T> using u_sizeof_first_A = IC<int, u_sizeof_first_B<T>::type::value + 0>;
static_assert(u_sizeof_first_A<int>::value == want);

// u_nondep_first: a non-dependent use inside another template first.
struct u_nondep_first;
template <class T> struct u_nondep_first_B { using type = IC<int, PS<T, u_nondep_first>::value>; };
template <class T> struct u_nondep_first_U { using type = u_nondep_first_B<int>::type; };
template <class T> using u_nondep_first_A = IC<int, u_nondep_first_B<T>::type::value + 0>;
static_assert(u_nondep_first_A<int>::value == want);

// u_class_first: a static assertion in a class formed the specialization.
struct u_class_first;
template <class T> struct u_class_first_B { using type = IC<int, PS<T, u_class_first>::value>; };
struct u_class_first_K { static_assert(u_class_first_B<int>::type::value > 0); };
template <class T> using u_class_first_A = IC<int, u_class_first_B<T>::type::value + 0>;
static_assert(u_class_first_A<int>::value == want);

// x_requires_inline: an inline requires-expression in a requires-clause.
struct x_requires_inline;
template <class T>
  requires requires { typename EI<PS<T, x_requires_inline>::value == 1, int>::type; }
IC<int, 1> x_requires_inline_f(T);
IC<int, 2> x_requires_inline_f(...);
template <class T> using x_requires_inline_A = IC<int, decltype(x_requires_inline_f(T()))::value + 0>;
static_assert(x_requires_inline_A<int>::value == want);

// x_ctad_guide: a deduction guide's return type.
struct x_ctad_guide;
template <class T> struct x_ctad_guide_G { template <class U> x_ctad_guide_G(U); using type = T; };
template <class U> x_ctad_guide_G(U) -> x_ctad_guide_G<IC<int, PS<U, x_ctad_guide>::value>>;
template <class T> using x_ctad_guide_A = IC<int, decltype(x_ctad_guide_G(T()))::type::value + 0>;
static_assert(x_ctad_guide_A<int>::value == want);

// t_ctor_req: a trait over a constructor whose requires-clause is charged.
struct t_ctor_req;
template <class T> struct t_ctor_req_S {
  template <class U> requires (PS<U, t_ctor_req>::value == 1) t_ctor_req_S(U);
};
template <class T> using t_ctor_req_A = IC<int, __is_constructible(t_ctor_req_S<T>, T) ? 1 : 2>;
static_assert(t_ctor_req_A<int>::value == want);

// c_abbrev: an abbreviated function template.
struct c_abbrev;
auto c_abbrev_f(auto x) -> IC<int, PS<decltype(x), c_abbrev>::value>;
template <class T> using c_abbrev_A = IC<int, decltype(c_abbrev_f(T()))::value + 0>;
static_assert(c_abbrev_A<int>::value == want);

// x_addr: the address of a function template specialization, its type
// deduced by another call.
struct x_addr;
template <class T> IC<int, PS<T, x_addr>::value> x_addr_f(T);
template <class R, class A> R x_addr_ret(R (*)(A));
template <class T> using x_addr_A = IC<int, decltype(x_addr_ret(&x_addr_f<T>))::value + 0>;
static_assert(x_addr_A<int>::value == want);

// x_ctad_warm: a deduction guide's specialization formed first.
struct x_ctad_warm;
template <class T> struct x_ctad_warm_G { template <class U> x_ctad_warm_G(U); using type = T; };
template <class U> x_ctad_warm_G(U) -> x_ctad_warm_G<IC<int, PS<U, x_ctad_warm>::value>>;
static_assert(decltype(x_ctad_warm_G(0))::type::value > 0);
template <class T> using x_ctad_warm_A = IC<int, decltype(x_ctad_warm_G(T()))::type::value + 0>;
static_assert(x_ctad_warm_A<int>::value == want);

// t_ctor_sfinae: a trait over a constructor template SFINAE'd in a
// parameter type.
struct t_ctor_sfinae;
template <class T> struct t_ctor_sfinae_S {
  template <class U> t_ctor_sfinae_S(U, typename EI<PS<U, t_ctor_sfinae>::value == 1, int>::type = 0);
};
template <class T> using t_ctor_sfinae_A = IC<int, __is_constructible(t_ctor_sfinae_S<T>, T) ? 1 : 2>;
static_assert(t_ctor_sfinae_A<int>::value == want);

// t_ctor_sfinae_conv: the same constructor read by a conversion trait.
struct t_ctor_sfinae_conv;
template <class T> struct t_ctor_sfinae_conv_S {
  template <class U> t_ctor_sfinae_conv_S(U, typename EI<PS<U, t_ctor_sfinae_conv>::value == 1, int>::type = 0);
};
template <class T> using t_ctor_sfinae_conv_A = IC<int, __is_convertible(T, t_ctor_sfinae_conv_S<T>) ? 1 : 2>;
static_assert(t_ctor_sfinae_conv_A<int>::value == want);

// t_ctor_sfinae_call: a constructor SFINAE'd in a parameter type, chosen by
// a function call's overload resolution.
struct t_ctor_sfinae_call;
template <class T> struct t_ctor_sfinae_call_S {
  template <class U> t_ctor_sfinae_call_S(U, typename EI<PS<U, t_ctor_sfinae_call>::value == 1, int>::type = 0);
};
template <class T> IC<int, 1> t_ctor_sfinae_call_f(t_ctor_sfinae_call_S<T>);
template <class T> IC<int, 2> t_ctor_sfinae_call_f(...);
template <class T> using t_ctor_sfinae_call_A = IC<int, decltype(t_ctor_sfinae_call_f<T>(T()))::value + 0>;
static_assert(t_ctor_sfinae_call_A<int>::value == want);

// Over-charged forms: on-demand parts and bodies that are not proved charge
// the clean twin too (a known limit, WP-5105).
// x_varinit: a variable template's initializer.
struct x_varinit;
template <class T> constexpr int x_varinit_v = PS<T, x_varinit>::value;
template <class T> using x_varinit_A = IC<int, x_varinit_v<T> + 0>;
static_assert(x_varinit_A<int>::value == want);

// x_body: a constexpr function template's body.
struct x_body;
template <class T> constexpr int x_body_f() { return PS<T, x_body>::value; }
template <class T> using x_body_A = IC<int, x_body_f<T>() + 0>;
static_assert(x_body_A<int>::value == want);

// m_auto: a member function with a deduced return type.
struct m_auto;
template <class T> struct m_auto_B { static auto get() { return IC<int, PS<T, m_auto>::value>(); } };
template <class T> using m_auto_A = IC<int, decltype(m_auto_B<T>::get())::value + 0>;
static_assert(m_auto_A<int>::value == want);

// m_enum: a member enumerator's value.
struct m_enum;
template <class T> struct m_enum_B { enum { value = PS<T, m_enum>::value }; };
template <class T> using m_enum_A = IC<int, m_enum_B<T>::value + 0>;
static_assert(m_enum_A<int>::value == want);

// x_varinit_call: a variable template's initializer read in a function
// template's return type.
struct x_varinit_call;
template <class T> constexpr int x_varinit_call_v = PS<T, x_varinit_call>::value;
template <class T> auto x_varinit_call_g(T) -> IC<int, x_varinit_call_v<T>>;
template <class T> using x_varinit_call_A = IC<int, decltype(x_varinit_call_g(T()))::value + 0>;
static_assert(x_varinit_call_A<int>::value == want);

// x_varinit_auto: a variable template whose type is deduced from its
// initializer.
struct x_varinit_auto;
template <class T> constexpr auto x_varinit_auto_v = IC<int, PS<T, x_varinit_auto>::value>{};
template <class T> using x_varinit_auto_A = IC<int, decltype(x_varinit_auto_v<T>)::value + 0>;
static_assert(x_varinit_auto_A<int>::value == want);

// x_body_mem: a constexpr static member function's body.
struct x_body_mem;
template <class T> struct x_body_mem_B { static constexpr int get() { return PS<T, x_body_mem>::value; } };
template <class T> using x_body_mem_A = IC<int, x_body_mem_B<T>::get() + 0>;
static_assert(x_body_mem_A<int>::value == want);

// x_body_call: a constexpr function template's body, its arguments deduced.
struct x_body_call;
template <class T> constexpr int x_body_call_f(T) { return PS<T, x_body_call>::value; }
template <class T> using x_body_call_A = IC<int, x_body_call_f(T()) + 0>;
static_assert(x_body_call_A<int>::value == want);

// m_auto_fn: a function template with a deduced return type.
struct m_auto_fn;
template <class T> auto m_auto_fn_f(T) { return IC<int, PS<T, m_auto_fn>::value>(); }
template <class T> using m_auto_fn_A = IC<int, decltype(m_auto_fn_f(T()))::value + 0>;
static_assert(m_auto_fn_A<int>::value == want);

// m_auto_mem: a non-static member function with a deduced return type.
struct m_auto_mem;
template <class T> struct m_auto_mem_B { auto get() { return IC<int, PS<T, m_auto_mem>::value>(); } };
template <class T> using m_auto_mem_A = IC<int, decltype(m_auto_mem_B<T>().get())::value + 0>;
static_assert(m_auto_mem_A<int>::value == want);

// m_auto_call: a deduced return type reached through another deduction.
struct m_auto_call;
template <class T> auto m_auto_call_f(T) { return IC<int, PS<T, m_auto_call>::value>(); }
template <class T> auto m_auto_call_g(T t) -> decltype(m_auto_call_f(t));
template <class T> using m_auto_call_A = IC<int, decltype(m_auto_call_g(T()))::value + 0>;
static_assert(m_auto_call_A<int>::value == want);

// m_local: a local class in a function template's body.
struct m_local;
template <class T> auto m_local_f(T) {
  struct L { using type = IC<int, PS<T, m_local>::value>; };
  return typename L::type();
}
template <class T> using m_local_A = IC<int, decltype(m_local_f(T()))::value + 0>;
static_assert(m_local_A<int>::value == want);

// m_sizeof: the size of a class specialization whose member's bound is the
// charged selection's value.
struct m_sizeof;
template <class T> struct m_sizeof_B { char c[PS<T, m_sizeof>::value]; };
template <class T> using m_sizeof_A = IC<int, sizeof(m_sizeof_B<T>) + 0>;
static_assert(m_sizeof_A<int>::value == want);

// m_sizeof_base: the size of a class whose base is such a class.
struct m_sizeof_base;
template <class T> struct m_sizeof_base_M { char c[PS<T, m_sizeof_base>::value]; };
template <class T> struct m_sizeof_base_B : m_sizeof_base_M<T> {};
template <class T> using m_sizeof_base_A = IC<int, sizeof(m_sizeof_base_B<T>) + 0>;
static_assert(m_sizeof_base_A<int>::value == want);

// m_sizeof_call: the size read in a function template's return type.
struct m_sizeof_call;
template <class T> struct m_sizeof_call_B { char c[PS<T, m_sizeof_call>::value]; };
template <class T> auto m_sizeof_call_g(T) -> IC<int, sizeof(m_sizeof_call_B<T>)>;
template <class T> using m_sizeof_call_A = IC<int, decltype(m_sizeof_call_g(T()))::value + 0>;
static_assert(m_sizeof_call_A<int>::value == want);

// x_lambda: a lambda's body in an alias.
struct x_lambda;
template <class T> using x_lambda_A = IC<int, [] { return PS<T, x_lambda>::value; }()>;
static_assert(x_lambda_A<int>::value == want);

// x_lambda_nested: a nested generic lambda in an alias (WP-5123).
struct x_lambda_nested;
template <class T> using x_lambda_nested_A = IC<
    int,
    decltype([](auto u) -> decltype([](auto v) -> IC<int, PS<decltype(v), x_lambda_nested>::value> {
      return {};
    }(u)) { return {}; }(T()))::value + 0>;
static_assert(x_lambda_nested_A<int>::value == want);
