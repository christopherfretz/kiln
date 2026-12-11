// Extent accounting (WP-5026): evaluated function, member-function, and
// constructor default arguments with dependent expressions (`noexcept`,
// `sizeof(S<T>)`, dependent constexpr call) charge reaching keys on both
// first instantiation and reuse.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-default-arg.refs

template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <class T> struct S { char a[sizeof(T)]; };
template <class T> constexpr bool dep_flag() { return noexcept(W<T>()); }

template <class T> constexpr bool fn_noexcept(bool b = noexcept(W<T>())) { return b; }
template <class T> constexpr unsigned fn_sizeof(unsigned n = sizeof(S<T>)) { return n; }
template <class T> constexpr bool fn_call(bool b = dep_flag<T>()) { return b; }

template <class T> struct MemberHost {
  constexpr bool mem(bool b = noexcept(W<T>())) const { return b; }
};

template <class T> struct CtorHost {
  bool v;
  constexpr CtorHost(bool b = noexcept(W<T>())) : v(b) {}
};

// Pre-warm `int` defaults before keys read them.
static_assert(fn_noexcept<int>());
static_assert(fn_sizeof<int>() == sizeof(int));
static_assert(fn_call<int>());
static_assert(MemberHost<int>{}.mem());
static_assert(CtorHost<int>{}.v);

// DefaultArg
template <class T, bool V = fn_noexcept<T>()> struct DefFnNoexcept {
  static constexpr bool value = V;
};
template <class T, unsigned V = fn_sizeof<T>()> struct DefFnSizeof {
  static constexpr unsigned value = V;
};
template <class T, bool V = fn_call<T>()> struct DefFnCall {
  static constexpr bool value = V;
};
template <class T, bool V = MemberHost<T>{}.mem()> struct DefMember {
  static constexpr bool value = V;
};
template <class T, bool V = CtorHost<T>{}.v> struct DefCtor {
  static constexpr bool value = V;
};

// Alias
template <class T> using AliasFn = IC<bool, fn_noexcept<T>()>;
template <class T> using AliasCtor = IC<bool, CtorHost<T>{}.v>;

// BaseClause
template <class T> struct BaseFn : IC<bool, fn_noexcept<T>()> {};
template <class T> struct BaseMember : IC<bool, MemberHost<T>{}.mem()> {};

// NttpType
template <class T, IC<bool, fn_noexcept<T>()> X = {}> struct NttpFn {
  static constexpr bool value = decltype(X)::value;
};

// PartialMatch
template <class T, class = IC<bool, true>> struct PartFn { static constexpr bool value = false; };
template <class T> struct PartFn<T, IC<bool, fn_noexcept<T>()>> { static constexpr bool value = true; };

// Satisfaction
template <class T> concept SatFn = fn_noexcept<T>();
template <class T> concept SatMember = MemberHost<T>{}.mem();
template <class T> concept SatCtor = CtorHost<T>{}.v;

static_assert(DefFnNoexcept<int>::value && !DefFnNoexcept<long>::value);
static_assert(DefFnSizeof<int>::value == sizeof(int) && DefFnSizeof<long>::value == sizeof(long));
static_assert(DefFnCall<int>::value && !DefFnCall<long>::value);
static_assert(DefMember<int>::value && !DefMember<long>::value);
static_assert(DefCtor<int>::value && !DefCtor<long>::value);
static_assert(AliasFn<int>::value && !AliasFn<long>::value);
static_assert(AliasCtor<int>::value && !AliasCtor<long>::value);
static_assert(BaseFn<int>::value && !BaseFn<long>::value);
static_assert(BaseMember<int>::value && !BaseMember<long>::value);
static_assert(NttpFn<int>::value && !NttpFn<long>::value);
static_assert(PartFn<int>::value && !PartFn<long>::value);
static_assert(SatFn<int> && !SatFn<long>);
static_assert(SatMember<int> && !SatMember<long>);
static_assert(SatCtor<int> && !SatCtor<long>);
