// Extent accounting (WP-5026): sibling evaluation and on-demand shapes —
// conversion function, constructor, operator call, and NSDMI (each direct,
// through a callee signature, and through a member typedef); dependent
// exception specification via decltype(&X<T>::f); function pointer argument
// to a plain wrapper apply(&g<T>); virtual call on a templated object; lambda
// in the root; and an uncommitted charging child scope propagating to parent.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-siblings.refs

template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };

// 1. Conversion function: direct, via signature, via member typedef.
template <class T> struct Conv {
  constexpr operator bool() const { return noexcept(W<T>()); }
};
template <class T> IC<bool, static_cast<bool>(Conv<T>{})> sig_conv(T);
template <class T> struct TdConv {
  using type = IC<bool, static_cast<bool>(Conv<T>{})>;
};
template <class T, bool V = static_cast<bool>(Conv<T>{})> struct DirectConv {
  static constexpr bool value = V;
};
template <class T, bool V = decltype(sig_conv(T{}))::value> struct SigConv {
  static constexpr bool value = V;
};
template <class T> using AliasTdConv = typename TdConv<T>::type;

// 2. Constructor: direct, via signature, via member typedef.
template <class T> struct Ctor {
  bool b;
  constexpr Ctor() : b(noexcept(W<T>())) {}
};
template <class T> IC<bool, Ctor<T>{}.b> sig_ctor(T);
template <class T> struct TdCtor {
  using type = IC<bool, Ctor<T>{}.b>;
};
template <class T, bool V = Ctor<T>{}.b> struct DirectCtor {
  static constexpr bool value = V;
};
template <class T, bool V = decltype(sig_ctor(T{}))::value> struct SigCtor {
  static constexpr bool value = V;
};
template <class T> using AliasTdCtor = typename TdCtor<T>::type;

// 3. Operator call: direct, via signature, via member typedef.
template <class T> struct OpCall {
  constexpr bool operator()() const { return noexcept(W<T>()); }
};
template <class T> IC<bool, OpCall<T>{}()> sig_op(T);
template <class T> struct TdOp {
  using type = IC<bool, OpCall<T>{}()>;
};
template <class T, bool V = OpCall<T>{}()> struct DirectOp {
  static constexpr bool value = V;
};
template <class T, bool V = decltype(sig_op(T{}))::value> struct SigOp {
  static constexpr bool value = V;
};
template <class T> using AliasTdOp = typename TdOp<T>::type;

// 4. Default member initializer (NSDMI): direct, via signature, via member typedef.
template <class T> struct Nsdmi {
  bool b = noexcept(W<T>());
};
template <class T> IC<bool, Nsdmi<T>{}.b> sig_nsdmi(T);
template <class T> struct TdNsdmi {
  using type = IC<bool, Nsdmi<T>{}.b>;
};
template <class T, bool V = Nsdmi<T>{}.b> struct DirectNsdmi {
  static constexpr bool value = V;
};
template <class T, bool V = decltype(sig_nsdmi(T{}))::value> struct SigNsdmi {
  static constexpr bool value = V;
};
template <class T> using AliasTdNsdmi = typename TdNsdmi<T>::type;

// 5. Dependent exception specification via decltype(&X<T>::f).
template <class T> struct ExcHost {
  void f() noexcept(noexcept(W<T>()));
};
template <class T> using AliasExc = decltype(&ExcHost<T>::f);
template <class T, bool V = __is_same(decltype(&ExcHost<T>::f), void (ExcHost<T>::*)() noexcept)>
struct DefExc {
  static constexpr bool value = V;
};

// 6. Function pointer argument to a plain constexpr wrapper apply(&g<T>).
template <class T> constexpr bool g_fn() { return noexcept(W<T>()); }
constexpr bool apply_fn(bool (*fp)()) { return fp(); }
template <class T, bool V = apply_fn(&g_fn<T>)> struct DefFnPtr {
  static constexpr bool value = V;
};
template <class T> using AliasFnPtr = IC<bool, apply_fn(&g_fn<T>)>;

// 7. Virtual call on a polymorphic templated object.
struct PolyBase {
  constexpr virtual bool probe() const { return false; }
};
template <class T> struct PolyDerived : PolyBase {
  constexpr bool probe() const override { return noexcept(W<T>()); }
};
constexpr bool call_virt(const PolyBase &b) { return b.probe(); }
template <class T, bool V = call_virt(PolyDerived<T>{})> struct DefVirt {
  static constexpr bool value = V;
};

// 8. Lambda in the constant-evaluation root.
template <class T, bool V = ([]() constexpr { return noexcept(W<T>()); }())>
struct DefLambda {
  static constexpr bool value = V;
};

// 9. Soft-failing charging child scope after an event (uncommitted Alias:
// creates a lambda so it cannot commit a failed key, propagating its charge
// to the enclosing Satisfaction scope).
template <class T>
using BadAlias = decltype([]() constexpr { return noexcept(W<T>()); }(),
                          typename IC<bool, noexcept(W<T>())>::missing{});
template <class T> concept SatBadAlias = requires { typename BadAlias<T>; };

static_assert(DirectConv<int>::value && !DirectConv<long>::value);
static_assert(SigConv<int>::value && !SigConv<long>::value);
static_assert(AliasTdConv<int>::value && !AliasTdConv<long>::value);
static_assert(DirectCtor<int>::value && !DirectCtor<long>::value);
static_assert(SigCtor<int>::value && !SigCtor<long>::value);
static_assert(AliasTdCtor<int>::value && !AliasTdCtor<long>::value);
static_assert(DirectOp<int>::value && !DirectOp<long>::value);
static_assert(SigOp<int>::value && !SigOp<long>::value);
static_assert(AliasTdOp<int>::value && !AliasTdOp<long>::value);
static_assert(DirectNsdmi<int>::value && !DirectNsdmi<long>::value);
static_assert(SigNsdmi<int>::value && !SigNsdmi<long>::value);
static_assert(AliasTdNsdmi<int>::value && !AliasTdNsdmi<long>::value);
static_assert(__is_same(AliasExc<int>, void (ExcHost<int>::*)() noexcept));
static_assert(__is_same(AliasExc<long>, void (ExcHost<long>::*)()));
static_assert(DefExc<int>::value && !DefExc<long>::value);
static_assert(DefFnPtr<int>::value && !DefFnPtr<long>::value);
static_assert(AliasFnPtr<int>::value && !AliasFnPtr<long>::value);
static_assert(DefVirt<int>::value && !DefVirt<long>::value);
static_assert(DefLambda<int>::value && !DefLambda<long>::value);
static_assert(!SatBadAlias<int> && !SatBadAlias<long>);
