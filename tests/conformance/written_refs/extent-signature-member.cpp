// Extent accounting (WP-5026): reading a dependent static data member or
// member enumerator in a callee signature or directly from a key charges the
// reaching key on both first instantiation and cached reuse.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-signature-member.refs

template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };

template <class T> struct Holder {
  static constexpr bool value = noexcept(W<T>());
  enum E { flag = noexcept(W<T>()) ? 1 : 0 };
};

template <class T> IC<bool, Holder<T>::value> sig_member(T);
template <class T> IC<int, Holder<T>::flag> sig_enum(T);

// Pre-warm `int` specializations before keys inspect them.
using Warm1 = decltype(sig_member(0));
using Warm2 = decltype(sig_enum(0));

// DefaultArg
template <class T, bool V = decltype(sig_member(T{}))::value> struct DefSig {
  static constexpr bool value = V;
};
template <class T, bool V = Holder<T>::value> struct DefDirect {
  static constexpr bool value = V;
};
template <class T, int V = decltype(sig_enum(T{}))::value> struct DefEnumSig {
  static constexpr int value = V;
};
template <class T, int V = Holder<T>::flag> struct DefEnumDirect {
  static constexpr int value = V;
};

// Alias (including direct read of Holder<T>::value and member enumerator)
template <class T> using AliasDirect = IC<bool, Holder<T>::value>;
template <class T> using AliasSig = decltype(sig_member(T{}));
template <class T> using AliasEnum = IC<int, Holder<T>::flag>;

// BaseClause
template <class T> struct BaseSig : decltype(sig_member(T{})) {};
template <class T> struct BaseDirect : IC<bool, Holder<T>::value> {};
template <class T> struct BaseEnum : IC<int, Holder<T>::flag> {};

// NttpType
template <class T, decltype(sig_member(T{})) X = {}> struct NttpSig {
  static constexpr bool value = decltype(X)::value;
};

// PartialMatch
template <class T, class = IC<bool, true>> struct PartSig {
  static constexpr bool value = false;
};
template <class T> struct PartSig<T, decltype(sig_member(T{}))> {
  static constexpr bool value = true;
};

// Satisfaction
template <class T> concept SatSig = decltype(sig_member(T{}))::value;
template <class T> concept SatDirect = Holder<T>::value;
template <class T> concept SatEnum = (Holder<T>::flag != 0);

static_assert(DefSig<int>::value && !DefSig<long>::value);
static_assert(DefDirect<int>::value && !DefDirect<long>::value);
static_assert(DefEnumSig<int>::value == 1 && DefEnumSig<long>::value == 0);
static_assert(DefEnumDirect<int>::value == 1 && DefEnumDirect<long>::value == 0);
static_assert(AliasDirect<int>::value && !AliasDirect<long>::value);
static_assert(AliasSig<int>::value && !AliasSig<long>::value);
static_assert(AliasEnum<int>::value == 1 && AliasEnum<long>::value == 0);
static_assert(BaseSig<int>::value && !BaseSig<long>::value);
static_assert(BaseDirect<int>::value && !BaseDirect<long>::value);
static_assert(BaseEnum<int>::value == 1 && BaseEnum<long>::value == 0);
static_assert(NttpSig<int>::value && !NttpSig<long>::value);
static_assert(PartSig<int>::value && !PartSig<long>::value);
static_assert(SatSig<int> && !SatSig<long>);
static_assert(SatDirect<int> && !SatDirect<long>);
static_assert(SatEnum<int> && !SatEnum<long>);
