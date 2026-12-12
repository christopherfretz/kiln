//@ expect: compile-ok
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: subst-var-init-closed-grammar-charge-values.refs
// WP-4996: VarInit fails closed for value reads (static member, constructor
// chain, failed candidate, enumerator, sizeof(U)), class-parameter candidate
// evaluations (direct and through owner member typedef), own-parameter
// qualified names (U::enabler::type, Extract<U>::type, decay_t<U>, dependent
// template default BoxDefault<U>), and disallowed candidate shapes (default
// template argument, NTTP, auto return, function parameter pack, noexcept(e),
// decltype parameter, class-type parameter, derived-pointer static_cast,
// explicit specialization of selected member template).

template <class T, T v>
struct IC {
  static constexpr T value = v;
};

template <class T>
T &&declval() noexcept;

void probe_fn(int) noexcept;
void probe_fn(long);

template <bool B, class T = void>
struct EI {};
template <class T>
struct EI<true, T> {
  using type = T;
};

template <bool B, class A, class C>
struct CondT {
  using type = A;
};
template <class A, class C>
struct CondT<false, A, C> {
  using type = C;
};

template <class T>
struct InnerCtor {
  template <class U = T>
  InnerCtor() noexcept(noexcept(probe_fn(declval<U>())));
};
template <class T>
struct WrapCtor {
  InnerCtor<T> m;
};

template <class T>
struct remove_ref {
  using type = T;
};
template <class T>
struct remove_ref<T &> {
  using type = T;
};
template <class T>
using decay_like_t = typename remove_ref<T>::type;

// --- 1. Value reads ---

// 1a. Static member value read (selected)
template <class T>
struct ValProv {
  static constexpr bool value = noexcept(probe_fn(declval<T>()));
};
template <class T>
struct HasValRead {
  template <class U>
  static char test(typename EI<U::value, int>::type *);
  template <class U>
  static double test(...);
  static const bool value = sizeof(test<ValProv<T>>(0)) == 1;
};
template <class T>
struct UseValRead : IC<bool, HasValRead<T>::value> {};
static_assert(UseValRead<int>::value);
static_assert(!UseValRead<long>::value);

// 1b. Static member value read through constructor-template chain
template <class T>
struct CtorValProv {
  static constexpr bool value = noexcept(WrapCtor<T>());
};
template <class T>
struct HasCtorValRead {
  template <class U>
  static char test(typename EI<U::value, int>::type *);
  template <class U>
  static double test(...);
  static const bool value = sizeof(test<CtorValProv<T>>(0)) == 1;
};
template <class T>
struct UseCtorValRead : IC<bool, HasCtorValRead<T>::value> {};
static_assert(UseCtorValRead<int>::value);
static_assert(!UseCtorValRead<long>::value);

// 1c. Value read in failing candidate
template <class T>
struct HasValReadFailed {
  template <class U>
  static double test(typename EI<!U::value, int>::type *);
  template <class U>
  static char test(...);
  static const bool value = sizeof(test<ValProv<T>>(0)) == 1;
};
template <class T>
struct UseValReadFailed : IC<bool, HasValReadFailed<T>::value> {};
static_assert(UseValReadFailed<int>::value);
static_assert(!UseValReadFailed<long>::value);

// 1d. Enumerator value read
template <class T>
struct EnumProv {
  enum : bool { flag = noexcept(probe_fn(declval<T>())) };
};
template <class T>
struct HasEnumRead {
  template <class U>
  static char test(typename EI<U::flag, int>::type *);
  template <class U>
  static double test(...);
  static const bool value = sizeof(test<EnumProv<T>>(0)) == 1;
};
template <class T>
struct UseEnumRead : IC<bool, HasEnumRead<T>::value> {};
static_assert(UseEnumRead<int>::value);
static_assert(!UseEnumRead<long>::value);

// 1e. sizeof(U) value read
template <class T>
struct SizedProv {
  char buf[noexcept(WrapCtor<T>()) ? 1 : 2];
};
template <class T>
struct HasSizeofRead {
  template <class U>
  static char test(typename EI<sizeof(U) == 1, int>::type *);
  template <class U>
  static double test(...);
  static const bool value = sizeof(test<SizedProv<T>>(0)) == 1;
};
template <class T>
struct UseSizeofRead : IC<bool, HasSizeofRead<T>::value> {};
static_assert(UseSizeofRead<int>::value);
static_assert(!UseSizeofRead<long>::value);

// --- 2. Class-parameter evaluation in candidates ---

// 2a. Non-template candidate using class parameter T
template <class T>
struct HasClassLevel {
  static char test(typename CondT<noexcept(WrapCtor<T>()), int *, int>::type);
  static double test(...);
  static const bool value = sizeof(test(static_cast<int *>(nullptr))) == 1;
};
template <class T>
struct UseClassLevel : IC<bool, HasClassLevel<T>::value> {};
static_assert(UseClassLevel<int>::value);
static_assert(!UseClassLevel<long>::value);

// 2b. Same through member typedef of the owner class
template <class T>
struct HasClassTypedef {
  using P = typename CondT<noexcept(WrapCtor<T>()), int *, int>::type;
  template <class U>
  static char test(P);
  template <class U>
  static double test(...);
  static const bool value = sizeof(test<T>(static_cast<int *>(nullptr))) == 1;
};
template <class T>
struct UseClassTypedef : IC<bool, HasClassTypedef<T>::value> {};
static_assert(UseClassTypedef<int>::value);
static_assert(!UseClassTypedef<long>::value);

// --- 3. Names depending on candidate's own parameter U ---

// 3a. typename U::enabler::type *
template <class T>
struct EnablerProv {
  using enabler = EI<noexcept(WrapCtor<T>()), int>;
};
template <class T>
struct HasOwnQualMember {
  template <class U>
  static char test(typename U::enabler::type *);
  template <class U>
  static double test(...);
  static const bool value = sizeof(test<EnablerProv<T>>(0)) == 1;
};
template <class T>
struct UseOwnQualMember : IC<bool, HasOwnQualMember<T>::value> {};
static_assert(UseOwnQualMember<int>::value);
static_assert(!UseOwnQualMember<long>::value);

// 3b. typename Extract<U>::type *
template <class U>
struct Extract : EI<noexcept(WrapCtor<U>()), int> {};
template <class T>
struct HasOwnQualTmpl {
  template <class U>
  static char test(typename Extract<U>::type *);
  template <class U>
  static double test(...);
  static const bool value = sizeof(test<T>(0)) == 1;
};
template <class T>
struct UseOwnQualTmpl : IC<bool, HasOwnQualTmpl<T>::value> {};
static_assert(UseOwnQualTmpl<int>::value);
static_assert(!UseOwnQualTmpl<long>::value);

// 3c. decay_like_t<U> * (alias template whose pattern qualifies U)
template <class T>
struct HasOwnAliasDecay {
  template <class U>
  static char test(decay_like_t<U> *);
  template <class U>
  static double test(...);
  static const bool value = sizeof(test<T>(0)) == 1;
};
template <class T>
struct UseOwnAliasDecay : IC<bool, HasOwnAliasDecay<T>::value> {};
static_assert(UseOwnAliasDecay<int>::value);
static_assert(UseOwnAliasDecay<long>::value);

// 3d. BoxDefault<U> * where BoxDefault has dependent default typename T::tag
template <bool>
struct MaybeTag {};
template <>
struct MaybeTag<true> {
  using tag = int;
};
template <class T>
struct TagProv : MaybeTag<noexcept(WrapCtor<T>())> {};
template <class X, class Tag = typename X::tag>
struct BoxDefault {};
template <class T>
struct HasDepDefaultArg {
  template <class U>
  static char test(BoxDefault<U> *);
  template <class U>
  static double test(...);
  static const bool value = sizeof(test<TagProv<T>>(0)) == 1;
};
template <class T>
struct UseDepDefaultArg : IC<bool, HasDepDefaultArg<T>::value> {};
static_assert(UseDepDefaultArg<int>::value);
static_assert(!UseDepDefaultArg<long>::value);

// --- 4. Disallowed candidate shapes ---

// 4a. Default template argument on candidate
template <class T>
struct HasCandDefTarg {
  template <class U, class = typename EI<noexcept(WrapCtor<U>())>::type>
  static char test(int);
  template <class U>
  static double test(...);
  static const bool value = sizeof(test<T>(0)) == 1;
};
template <class T>
struct UseCandDefTarg : IC<bool, HasCandDefTarg<T>::value> {};
static_assert(UseCandDefTarg<int>::value);
static_assert(!UseCandDefTarg<long>::value);

// 4b. Non-type template parameter on candidate
template <class T>
struct HasCandNttp {
  template <int N>
  static char test(int);
  template <int N>
  static double test(...);
  static const bool value = sizeof(test<1>(0)) == 1;
};
template <class T>
struct UseCandNttp : IC<bool, HasCandNttp<T>::value> {};
static_assert(UseCandNttp<int>::value);
static_assert(UseCandNttp<long>::value);

// 4c. Auto return type on candidate
template <class T>
struct HasCandAutoRet {
  template <class U>
  static auto test(int) {
    return char{};
  }
  template <class U>
  static double test(...);
  static const bool value = sizeof(test<T>(0)) == 1;
};
template <class T>
struct UseCandAutoRet : IC<bool, HasCandAutoRet<T>::value> {};
static_assert(UseCandAutoRet<int>::value);
static_assert(UseCandAutoRet<long>::value);

// 4d. Function parameter pack on candidate
template <class T>
struct HasCandFnPack {
  template <class... Us>
  static char test(Us...);
  static double test(...);
  static const bool value = sizeof(test(0)) == 1;
};
template <class T>
struct UseCandFnPack : IC<bool, HasCandFnPack<T>::value> {};
static_assert(UseCandFnPack<int>::value);
static_assert(UseCandFnPack<long>::value);

// 4e. noexcept(expr) on candidate
template <class T>
struct HasCandNoexceptExpr {
  template <class U>
  static char test(int) noexcept(noexcept(WrapCtor<T>()));
  template <class U>
  static double test(...);
  static const bool value = sizeof(test<T>(0)) == 1;
};
template <class T>
struct UseCandNoexceptExpr : IC<bool, HasCandNoexceptExpr<T>::value> {};
static_assert(UseCandNoexceptExpr<int>::value);
static_assert(UseCandNoexceptExpr<long>::value);

// 4f. decltype in parameter
template <class T>
struct HasCandDecltypeParam {
  template <class U>
  static char test(decltype(probe_fn(declval<U>()), 0));
  template <class U>
  static double test(...);
  static const bool value = sizeof(test<T>(0)) == 1;
};
template <class T>
struct UseCandDecltypeParam : IC<bool, HasCandDecltypeParam<T>::value> {};
static_assert(UseCandDecltypeParam<int>::value);
static_assert(UseCandDecltypeParam<long>::value);

// 4g. Class-type parameter on candidate
struct DummyParam {
  DummyParam(int);
};
template <class T>
struct HasCandClassParam {
  template <class U>
  static char test(DummyParam);
  template <class U>
  static double test(...);
  static const bool value = sizeof(test<T>(0)) == 1;
};
template <class T>
struct UseCandClassParam : IC<bool, HasCandClassParam<T>::value> {};
static_assert(UseCandClassParam<int>::value);
static_assert(UseCandClassParam<long>::value);

// 4h. Argument static_cast<Derived<T> *>(nullptr) against test(Base<T> *)
template <class T>
struct BaseArg {};
struct OtherBase {};
template <class T>
struct DerivedArg : CondT<noexcept(WrapCtor<T>()), BaseArg<T>, OtherBase>::type {};
template <class T>
struct HasDerivedCastArg {
  static char test(BaseArg<T> *);
  static double test(...);
  static const bool value = sizeof(test(static_cast<DerivedArg<T> *>(nullptr))) == 1;
};
template <class T>
struct UseDerivedCastArg : IC<bool, HasDerivedCastArg<T>::value> {};
static_assert(UseDerivedCastArg<int>::value);
static_assert(!UseDerivedCastArg<long>::value);

// 4i. Explicitly specialized selected member template (CWG 727)
template <class T>
struct HasExplicitSpecCand {
  template <class U>
  static char test(int);
  template <>
  char test<int>(int);
  static const bool value = sizeof(test<T>(0)) == 1;
};
template <class T>
struct UseExplicitSpecCand : IC<bool, HasExplicitSpecCand<T>::value> {};
static_assert(UseExplicitSpecCand<int>::value);

// 3d, BoxDefault<TagProv<long>>: the default fails because `tag` is not in
// TagProv<long>, and the lookup goes on into the base chosen by
// base-clause:TagProv<long>, which has an unaccounted miss: the failed
// default charges (unaccounted=1). The found TagProv<int> row still
// delegates to base-clause:TagProv<int>.
