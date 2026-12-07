namespace N { struct X {}; }
template<class T> concept HasBar = requires(T t) { bar(t); };
template<class T> struct Tr { static constexpr bool value = HasBar<T>; };
template<class T> constexpr bool probe() { return HasBar<T>; }

template<bool B> struct Bv {};
template<bool B, class R = void> struct en {};
template<class R> struct en<true, R> { using type = R; };
template<bool B, class R = void> using en_t = typename en<B, R>::type;

template<class T, class = Bv<true>> struct P { static constexpr bool value = false; };
template<class T> struct P<T, Bv<Tr<T>::value>> { static constexpr bool value = true; };

template<class T, class = Bv<true>> struct TypeSource {};
template<class T> struct TypeSource<T, Bv<Tr<T>::value>> { using type = int; };

template<class T, class = Bv<true>> struct TypeSourceSafe { using type = char; };
template<class T> struct TypeSourceSafe<T, Bv<Tr<T>::value>> { using type = int; };

template<class T, class = Bv<true>> struct Fixed;
template<class T> struct Fixed<T, Bv<true>> {
  using type = int;
  static constexpr bool value = true;
};

// 2. Alias-template keys (including enable_if_t wrapper shapes and nesting).
template<class T> using en_bar_t = en_t<Tr<T>::value>;
template<class T> using en_call_t = en_t<probe<T>()>;
template<class T> using en_partial_t = typename TypeSource<T>::type;
template<class T> using wrap_bar_t = en_bar_t<T>;
template<class T> using id_t = T*;

template<class T, class = en_t<Tr<T>::value>> int f_en_t(T) { return 0; }
template<class T, class = en_bar_t<T>> int f_alias_def(T) { return 0; }
template<class T, class = wrap_bar_t<T>> int f_nested_alias_def(T) { return 0; }

template<class T, class = void> struct P_alias { static constexpr bool value = false; };
template<class T> struct P_alias<T, en_bar_t<T>> { static constexpr bool value = true; };

// 3. Typedefs depending on a partial's value.
template<class T> struct Box { using type = Bv<P<T>::value>; };
template<class T> struct BoxTypedef { typedef Bv<P<T>::value> type; };

// 4. Outer-argument member partials/defaults and typedefs in O<A> with no partial.
template<class U> struct Outer {
  template<class T, class = Bv<true>> struct Inner { static constexpr bool value = false; };
  template<class T> struct Inner<T, Bv<Tr<U>::value>> { static constexpr bool value = true; };

  template<class T, class = Bv<true>> static constexpr bool inner_var = false;
  template<class T> static constexpr bool inner_var<T, Bv<Tr<U>::value>> = true;

  template<class T, class = Bv<Tr<U>::value>> struct InnerDef { static constexpr bool value = false; };
  template<class T> struct InnerDef<T, Bv<true>> { static constexpr bool value = true; };

  using dep_type = Bv<Tr<U>::value>;
  using partial_type = typename TypeSourceSafe<U>::type;
  using pure_type = U*;

  template<class T> using member_en = en_t<Tr<U>::value && sizeof(T) != 0, T>;
  template<class T> using pure_member_alias = T*;
  template<class T> static auto member_ret(T) -> Bv<Tr<U>::value> { return {}; }
  template<class T> static U* pure_member_ret(T) { return nullptr; }
};

template<class U> struct PureOuter {
  template<class T, class V = U> struct M { static constexpr bool value = false; };
  template<class T> struct M<T, U> { static constexpr bool value = true; };
};

// 5. Constrained variable-template partial read inside accepted deduction.
template<class T> constexpr bool vimpl = false;
template<class T> requires HasBar<T> constexpr bool vimpl<T> = true;

template<class T, bool B = vimpl<T>> int f_vimpl_def(T) { return 0; }
template<class T, bool B = vimpl<T>, class = typename en<B>::type> int f_vimpl_def_en(T) { return 0; }
template<class T> auto f_vimpl_ret(T) -> typename en<vimpl<T>, int>::type { return 0; }

template<class T> constexpr bool is_ptr = false;
template<class T> constexpr bool is_ptr<T*> = true;
template<class T, bool B = is_ptr<T>> int f_pure_vdef(T) { return 0; }

// 1. SFINAE in return types (trailing, leading, constexpr call, partial,
//    enable_if_t, alias, typedef, decltype value, nested deduction, and control).
template<class T> auto ret_trailing_val(T) -> typename en<Tr<T>::value, int>::type { return 0; }
template<class T> typename en<Tr<T>::value, int>::type ret_leading_val(T) { return 0; }
template<class T> auto ret_call(T) -> typename en<probe<T>(), int>::type { return 0; }
template<class T> auto ret_partial(T) -> typename TypeSource<T>::type { return 0; }
template<class T> auto ret_en_t(T) -> en_t<Tr<T>::value, int> { return 0; }
template<class T> auto ret_alias(T) -> en_bar_t<T> {}
template<class T> auto ret_typedef(T) -> typename en<__is_same(typename BoxTypedef<T>::type, Bv<true>), int>::type { return 0; }
template<class T> auto ret_decltype_val(T) -> decltype(typename en<Tr<T>::value, int>::type{}) { return 0; }
template<class T> auto ret_nested_call(T x) -> decltype(ret_trailing_val(x)) { return 0; }
template<class T> int param_sfinae(T, typename en<Tr<T>::value, int>::type = 0) { return 0; }
template<class T> auto ret_stable(T) -> typename Fixed<T>::type { return 0; }

#ifdef PROOF
namespace N { void bar(X); }
#endif

#ifdef WARM
constexpr bool warm_p = P<N::X>::value;
constexpr bool warm_outer_inner = Outer<N::X>::template Inner<int>::value;
constexpr bool warm_outer_var = Outer<N::X>::template inner_var<int>;
constexpr bool warm_outer_def = Outer<N::X>::template InnerDef<int>::value;
using WarmBox = typename Box<N::X>::type;
using WarmBoxTypedef = typename BoxTypedef<N::X>::type;
using WarmOuterDep = typename Outer<N::X>::dep_type;
using WarmOuterPartial = typename Outer<N::X>::partial_type;
using WarmOuterPure = typename Outer<N::X>::pure_type;
constexpr bool warm_pure_outer = PureOuter<N::X>::template M<int>::value;
using WarmVimplDef = decltype(f_vimpl_def(N::X{}));
using WarmPureVdef = decltype(f_pure_vdef(N::X{}));
using WarmRetStable = decltype(ret_stable(N::X{}));
using WarmId = id_t<N::X>;
using WarmPureMemberAlias = typename Outer<N::X>::template pure_member_alias<int>;
using WarmPureMemberRet = decltype(Outer<N::X>::pure_member_ret(0));
using WarmMemberRet = decltype(Outer<N::X>::member_ret(0));
#ifdef PROOF
using WarmEnBar = en_bar_t<N::X>;
using WarmEnCall = en_call_t<N::X>;
using WarmEnPartial = en_partial_t<N::X>;
using WarmWrapBar = wrap_bar_t<N::X>;
using WarmMemberEn = typename Outer<N::X>::template member_en<int>;
using WarmParamSfinae = decltype(param_sfinae(N::X{}));
using WarmFEnT = decltype(f_en_t(N::X{}));
using WarmFAliasDef = decltype(f_alias_def(N::X{}));
using WarmFNestedAliasDef = decltype(f_nested_alias_def(N::X{}));
constexpr bool warm_p_alias = P_alias<N::X>::value;
using WarmVimplDefEn = decltype(f_vimpl_def_en(N::X{}));
using WarmVimplRet = decltype(f_vimpl_ret(N::X{}));
using WarmRetTrailing = decltype(ret_trailing_val(N::X{}));
using WarmRetLeading = decltype(ret_leading_val(N::X{}));
using WarmRetCall = decltype(ret_call(N::X{}));
using WarmRetPartial = decltype(ret_partial(N::X{}));
using WarmRetEnT = decltype(ret_en_t(N::X{}));
using WarmRetAlias = decltype(ret_alias(N::X{}));
using WarmRetTypedef = decltype(ret_typedef(N::X{}));
using WarmRetDecltype = decltype(ret_decltype_val(N::X{}));
using WarmRetNested = decltype(ret_nested_call(N::X{}));
#endif
#endif

// Consumers (concepts tested in both PROOF and !PROOF, cold, warm, and PCH).
template<class U> concept RetTrailingVal = requires(U u) { ret_trailing_val(u); };
template<class U> concept RetLeadingVal = requires(U u) { ret_leading_val(u); };
template<class U> concept RetCall = requires(U u) { ret_call(u); };
template<class U> concept RetPartial = requires(U u) { ret_partial(u); };
template<class U> concept RetEnT = requires(U u) { ret_en_t(u); };
template<class U> concept RetAlias = requires(U u) { ret_alias(u); };
template<class U> concept RetTypedef = requires(U u) { ret_typedef(u); };
template<class U> concept RetDecltypeVal = requires(U u) { ret_decltype_val(u); };
template<class U> concept RetNestedCall = requires(U u) { ret_nested_call(u); };
template<class U> concept ParamSfinae = requires(U u) { param_sfinae(u); };

template<class U> concept AliasDirect = requires { typename en_bar_t<U>; };
template<class U> concept AliasCall = requires { typename en_call_t<U>; };
template<class U> concept AliasPartial = requires { typename en_partial_t<U>; };
template<class U> concept AliasNested = requires { typename wrap_bar_t<U>; };
template<class U> concept DeducedEnT = requires(U u) { f_en_t(u); };
template<class U> concept DeducedAliasDef = requires(U u) { f_alias_def(u); };
template<class U> concept DeducedNestedAliasDef = requires(U u) { f_nested_alias_def(u); };
template<class U> concept PartialViaAlias = P_alias<U>::value;

template<class U> concept TypedefPartialVal = __is_same(typename Box<U>::type, Bv<true>);
template<class U> concept TypedefPartialC = __is_same(typename BoxTypedef<U>::type, Bv<true>);

template<class U> concept OuterMemberPartial = Outer<U>::template Inner<int>::value;
template<class U> concept OuterMemberVarPartial = Outer<U>::template inner_var<int>;
template<class U> concept OuterMemberDefault = Outer<U>::template InnerDef<int>::value;
template<class U> concept OuterTypedefVal = __is_same(typename Outer<U>::dep_type, Bv<true>);
template<class U> concept OuterTypedefPartial = __is_same(typename Outer<U>::partial_type, int);
template<class U> concept OuterMemberAlias = requires { typename Outer<U>::template member_en<int>; };
template<class U> concept OuterMemberRet = __is_same(decltype(Outer<U>::member_ret(0)), Bv<true>);

template<class U> concept DeducedVarPartialDef = requires(U u) { f_vimpl_def(u); };
template<class U> concept DeducedVarPartialDefEn = requires(U u) { f_vimpl_def_en(u); };
template<class U> concept DeducedVarPartialRet = requires(U u) { f_vimpl_ret(u); };

template<class U> concept StableRet = requires(U u) { ret_stable(u); };
template<class U> concept StableAlias = requires { typename id_t<U>; };
template<class U> concept StableTypedef = __is_same(typename Outer<U>::pure_type, U*);
template<class U> concept StableOuterPartial = PureOuter<U>::template M<int>::value;
template<class U> concept StableOuterMemberAlias = requires { typename Outer<U>::template pure_member_alias<int>; };
template<class U> concept StableOuterMemberRet = requires { Outer<U>::pure_member_ret(0); };
template<class U> concept StableVarPartialDef = requires(U u) { f_pure_vdef(u); };

#ifdef PROOF
static_assert(RetTrailingVal<N::X> && RetLeadingVal<N::X> && RetCall<N::X>);
static_assert(RetPartial<N::X> && RetEnT<N::X> && RetAlias<N::X>);
static_assert(RetTypedef<N::X> && RetDecltypeVal<N::X> && RetNestedCall<N::X> && ParamSfinae<N::X>);
static_assert(AliasDirect<N::X> && AliasCall<N::X> && AliasPartial<N::X> && AliasNested<N::X>);
static_assert(DeducedEnT<N::X> && DeducedAliasDef<N::X> && DeducedNestedAliasDef<N::X>);
static_assert(PartialViaAlias<N::X>);
static_assert(TypedefPartialVal<N::X> && TypedefPartialC<N::X>);
static_assert(OuterMemberPartial<N::X> && OuterMemberVarPartial<N::X> && OuterMemberDefault<N::X>);
static_assert(OuterTypedefVal<N::X> && OuterTypedefPartial<N::X> && OuterMemberAlias<N::X> && OuterMemberRet<N::X>);
static_assert(DeducedVarPartialDef<N::X> && DeducedVarPartialDefEn<N::X> && DeducedVarPartialRet<N::X>);
#else
static_assert(!RetTrailingVal<N::X> && !RetLeadingVal<N::X> && !RetCall<N::X>);
static_assert(!RetPartial<N::X> && !RetEnT<N::X> && !RetAlias<N::X>);
static_assert(!RetTypedef<N::X> && !RetDecltypeVal<N::X> && !RetNestedCall<N::X> && !ParamSfinae<N::X>);
static_assert(!AliasDirect<N::X> && !AliasCall<N::X> && !AliasPartial<N::X> && !AliasNested<N::X>);
static_assert(!DeducedEnT<N::X> && !DeducedAliasDef<N::X> && !DeducedNestedAliasDef<N::X>);
static_assert(!PartialViaAlias<N::X>);
static_assert(!TypedefPartialVal<N::X> && !TypedefPartialC<N::X>);
static_assert(!OuterMemberPartial<N::X> && !OuterMemberVarPartial<N::X> && !OuterMemberDefault<N::X>);
static_assert(!OuterTypedefVal<N::X> && !OuterTypedefPartial<N::X> && !OuterMemberAlias<N::X> && !OuterMemberRet<N::X>);
static_assert(DeducedVarPartialDef<N::X> && !DeducedVarPartialDefEn<N::X> && !DeducedVarPartialRet<N::X>);
#endif
static_assert(StableRet<N::X> && StableAlias<N::X> && StableTypedef<N::X>);
static_assert(StableOuterPartial<N::X> && StableOuterMemberAlias<N::X> && StableOuterMemberRet<N::X>);
static_assert(StableVarPartialDef<N::X>);
