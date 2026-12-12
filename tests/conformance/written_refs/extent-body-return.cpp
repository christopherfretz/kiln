// Extent accounting (WP-5026): on-demand function bodies reached for return
// type deduction (`auto`, `decltype(auto)`) and placeholder / unknown-bound
// variable templates charge every reaching key on both first instantiation and
// cached reuse after an earlier unrelated use.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-body-return.refs

template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <class T> struct S { char a[sizeof(T)]; };

template <class T> auto ret_noexcept(T) { return IC<bool, noexcept(W<T>())>{}; }
template <class T> auto ret_sizeof(T) { return IC<unsigned, sizeof(S<T>)>{}; }
template <class T> decltype(auto) ret_decltype_auto(T) {
  return IC<bool, noexcept(W<T>())>{};
}
template <class T> auto var_auto = IC<bool, noexcept(W<T>())>{};
template <class... Ts> const int var_arr[] = { (int)sizeof(S<Ts>)... };

// Pre-warm one specialization of each so subsequent keys exercise reuse.
using Warm1 = decltype(ret_noexcept(0));
using Warm2 = decltype(ret_sizeof(0));
using Warm3 = decltype(ret_decltype_auto(0));
using Warm4 = decltype(var_auto<int>);
using Warm5 = decltype(var_arr<int>);

// DefaultArg
template <class T, bool V = decltype(ret_noexcept(T{}))::value> struct DefNoexcept {
  static constexpr bool value = V;
};
template <class T, unsigned V = decltype(ret_sizeof(T{}))::value> struct DefSizeof {
  static constexpr unsigned value = V;
};
template <class T, bool V = decltype(ret_decltype_auto(T{}))::value> struct DefDeclAuto {
  static constexpr bool value = V;
};
template <class T, bool V = decltype(var_auto<T>)::value> struct DefVarAuto {
  static constexpr bool value = V;
};
template <class T, unsigned V = sizeof(var_arr<T>)> struct DefVarArr {
  static constexpr unsigned value = V;
};

// Alias
template <class T> using AliasNoexcept = decltype(ret_noexcept(T{}));
template <class T> using AliasVarAuto = decltype(var_auto<T>);

// BaseClause
template <class T> struct BaseNoexcept : decltype(ret_noexcept(T{})) {};
template <class T> struct BaseVarAuto : decltype(var_auto<T>) {};

// NttpType
template <class T, decltype(ret_noexcept(T{})) X = {}> struct NttpNoexcept {
  static constexpr bool value = decltype(X)::value;
};

// PartialMatch
template <class T, class = void> struct PartRet { static constexpr bool value = false; };
template <class T> struct PartRet<T, typename IC<bool, decltype(ret_noexcept(T{}))::value>::value_type *> {};
template <class T, class = IC<bool, true>> struct PartMatchRet {
  static constexpr bool value = false;
};
template <class T> struct PartMatchRet<T, decltype(ret_noexcept(T{}))> {
  static constexpr bool value = true;
};

// Satisfaction
template <class T> concept SatNoexcept = decltype(ret_noexcept(T{}))::value;
template <class T> concept SatVarAuto = decltype(var_auto<T>)::value;

// Both warm (`int`) and cold (`long`) specializations must charge identically.
static_assert(DefNoexcept<int>::value && !DefNoexcept<long>::value);
static_assert(DefSizeof<int>::value == sizeof(int) && DefSizeof<long>::value == sizeof(long));
static_assert(DefDeclAuto<int>::value && !DefDeclAuto<long>::value);
static_assert(DefVarAuto<int>::value && !DefVarAuto<long>::value);
static_assert(DefVarArr<int>::value == sizeof(int) && DefVarArr<long>::value == sizeof(int));
static_assert(AliasNoexcept<int>::value && !AliasNoexcept<long>::value);
static_assert(AliasVarAuto<int>::value && !AliasVarAuto<long>::value);
static_assert(BaseNoexcept<int>::value && !BaseNoexcept<long>::value);
static_assert(BaseVarAuto<int>::value && !BaseVarAuto<long>::value);
static_assert(NttpNoexcept<int>::value && !NttpNoexcept<long>::value);
static_assert(PartMatchRet<int>::value && !PartMatchRet<long>::value);
static_assert(SatNoexcept<int> && !SatNoexcept<long>);
static_assert(SatVarAuto<int> && !SatVarAuto<long>);
