// WP-4696, WP-4712: pure dependent value initializers and pure dependent
// base-specifier chains close their substitution key accounts without
// spurious misses, while impure bases, constrained/non-structural partials,
// and template-instantiated layout checks remain fail-closed.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: subst-pure-dependent-values.refs

// WP-4696(a): dependent-base member lookup inside a partial match.
template<class T> struct PureBase { using X = void; };
template<class T> struct PureDerived : PureBase<T> {};
template<class T, class = void> struct MatchPureBase {
  static constexpr int v = 0;
};
template<class T> struct MatchPureBase<T, typename PureDerived<T>::X> {
  static constexpr int v = 1;
};
static_assert(MatchPureBase<int>::v == 1);

// WP-4696(b): pure integral_constant / remove_cv / is_integral / __select defaults.
namespace traits {
template<class T, T V> struct integral_constant {
  static constexpr T value = V;
  using type = integral_constant<T, V>;
};
using true_type = integral_constant<bool, true>;
using false_type = integral_constant<bool, false>;

template<class T> struct is_const : false_type {};
template<class T> struct is_const<const T> : true_type {};
template<class T> struct is_volatile : false_type {};
template<class T> struct is_volatile<volatile T> : true_type {};

template<class T> struct remove_cv { using type = T; };
template<class T> struct remove_cv<const T> { using type = T; };
template<class T> struct remove_cv<volatile T> { using type = T; };
template<class T> struct remove_cv<const volatile T> { using type = T; };
template<class T> using remove_cv_t = typename remove_cv<T>::type;

template<class T> struct is_int_helper : false_type {};
template<> struct is_int_helper<int> : true_type {};
template<class T> struct is_integral : is_int_helper<remove_cv_t<T>>::type {};

template<class Q, class U, bool = is_const<Q>::value, bool = is_volatile<Q>::value>
struct match_cv { using type = U; };
template<class T, bool = is_integral<T>::value>
struct selector { using type = T; };

template<class...> struct list {};
template<class T, class... U> struct list<T, U...> : list<U...> {
  static constexpr unsigned long size = sizeof(T);
};
template<unsigned long Sz, class L, bool = (Sz <= L::size)> struct pick;
template<unsigned long Sz, class U, class... Us>
struct pick<Sz, list<U, Us...>, true> { using type = U; };
template<unsigned long Sz, class U, class... Us>
struct pick<Sz, list<U, Us...>, false> : pick<Sz, list<Us...>> {};

using cv_t = typename match_cv<void* const, void*>::type;
using sel_int = typename selector<const int>::type;
using picked = typename pick<4UL, list<unsigned char, unsigned short, unsigned int>>::type;
static_assert(__is_same(picked, unsigned int));
}

// WP-4712(a): destructor constraint reading pure variable template initializer.
template<class T> constexpr bool is_size4 = sizeof(T) == 4;
template<class T> constexpr bool is_size8 = sizeof(T) == 8;
template<class T> struct DtorSat { ~DtorSat() requires is_size4<T>; ~DtorSat(); };
template<class T> struct DtorUnsat { ~DtorUnsat() requires is_size8<T>; ~DtorUnsat(); };
static_assert(sizeof(DtorSat<int>) == 1);
static_assert(sizeof(DtorUnsat<int>) == 1);

// WP-4712(b): inherited constant<true>::value through selected partial in default arg.
namespace legacy {
template<bool B> struct constant { static constexpr bool value = B; };
template<bool, class T = void> struct enable_if {};
template<class T> struct enable_if<true, T> { using type = T; };
template<bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;
template<class E, class = void> struct is_mask : constant<false> {};
template<class E> struct is_mask<E, enable_if_t<(sizeof(E::last) >= 0)>> : constant<true> {};
enum class Flags : unsigned { last = 2 };
template<class E, class = enable_if_t<is_mask<E>::value>>
constexpr unsigned BitWidth = static_cast<unsigned>(E::last);
static_assert(BitWidth<Flags> == 2);
}

// Scalar conditional operator in pure dependent value initializer (WP-4696).
template<class T, T V> struct CondOp { static constexpr int value = V ? 1 : 2; };
template<class T, int = CondOp<T, 3>::value> struct UseCond { static constexpr int v = 1; };
static_assert(UseCond<int>::v == 1);

// Soundness controls (must stay fail-closed with unaccounted-misses=1).
namespace std {
struct strong_ordering {
  signed char v;
  static const strong_ordering less, equal, greater;
  friend constexpr bool operator==(strong_ordering a, int) { return a.v == 0; }
};
inline constexpr strong_ordering strong_ordering::less{-1};
inline constexpr strong_ordering strong_ordering::equal{0};
inline constexpr strong_ordering strong_ordering::greater{1};
}

namespace soundness {
namespace N {
struct X {};
enum E { a = 1, b = 2 };
struct ConvInt {
  constexpr operator int() const { return 1; }
};
}
template<class T> concept HasBar = requires(T t) { bar(t); };
template<class T> struct Box { char a[HasBar<T> ? 4 : 8]; };
template<class T> struct SizeOf { static constexpr unsigned value = sizeof(T); };
template<class T> concept BoxFour = SizeOf<Box<T>>::value == 4;
template<class T> struct DtorBox { ~DtorBox() requires is_size4<T>; ~DtorBox(); };

template<bool, class Yes, class No> struct Cond { using type = No; };
template<class Yes, class No> struct Cond<true, Yes, No> { using type = Yes; };
struct Yes { static constexpr bool value = true; };
struct No { static constexpr bool value = false; };
template<class T> struct BaseTrait : Cond<HasBar<T>, Yes, No>::type {};
template<class T> struct Wrapper : T {};
template<class T> concept ViaWrapper = Wrapper<BaseTrait<T>>::value;
template<class T> struct SiblingImpure : PureBase<T>, Cond<HasBar<T>, Yes, No>::type {};
template<class T, class = void> struct MatchSibling { static constexpr int v = 0; };
template<class T> struct MatchSibling<T, typename SiblingImpure<T>::X> {
  static constexpr int v = 1;
};

// Enum-operand builtin operators are subject to ADL ([over.match.oper]/1)
// and must stay fail-closed even when resolved to a builtin operator.
template<class T, T V> struct OrV { static constexpr int value = V | V; };
template<class T, int = OrV<T, T::a>::value> struct UseOr { static constexpr int v = 1; };
template<class T, T V> struct NegV { static constexpr int value = -V; };
template<class T, int = NegV<T, T::a>::value> struct UseNeg { static constexpr int v = 1; };
template<class T, T V> struct EqV { static constexpr bool value = V == V; };
template<class T, bool = EqV<T, T::a>::value> struct UseEq { static constexpr int v = 1; };
template<class T, T V> struct CmpV { static constexpr bool value = (V <=> V) == 0; };
template<class T, bool = CmpV<T, T::a>::value> struct UseCmp { static constexpr int v = 1; };
template<class T, T V> constexpr int orv = V | V;
template<class T> struct DtOr { ~DtOr() requires (orv<T, T::a> == 1); ~DtOr(); };
template<class T, T V> constexpr int negv = -V;
template<class T> struct DtNeg { ~DtNeg() requires (negv<T, T::a> == -1); ~DtNeg(); };
template<class T, T V> constexpr bool eqv = V == V;
template<class T> struct DtEq { ~DtEq() requires (eqv<T, T::a>); ~DtEq(); };
template<class T, T V> constexpr bool cmpv = (V <=> V) == 0;
template<class T> struct DtCmp { ~DtCmp() requires (cmpv<T, T::a>); ~DtCmp(); };
template<class T, int = CondOp<T, T::a>::value> struct UseCondEnum { static constexpr int v = 1; };
template<class T, T V> struct CondConv { static constexpr int value = V ? N::ConvInt{} : 2; };
template<class T, int = CondConv<T, 1>::value> struct UseCondConv { static constexpr int v = 1; };

static_assert(!BoxFour<N::X>);
static_assert(!ViaWrapper<N::X>);
static_assert(MatchSibling<N::X>::v == 1);
static_assert(sizeof(DtorBox<Box<N::X>>) == 1);
static_assert(UseOr<N::E>::v == 1);
static_assert(UseNeg<N::E>::v == 1);
static_assert(UseEq<N::E>::v == 1);
static_assert(UseCmp<N::E>::v == 1);
static_assert(sizeof(DtOr<N::E>) == 1);
static_assert(sizeof(DtNeg<N::E>) == 1);
static_assert(sizeof(DtEq<N::E>) == 1);
static_assert(sizeof(DtCmp<N::E>) == 1);
static_assert(UseCondEnum<N::E>::v == 1);
static_assert(UseCondConv<int>::v == 1);
}
