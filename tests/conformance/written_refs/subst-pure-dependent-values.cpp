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

// Soundness controls (must stay fail-closed with unaccounted-misses=1).
namespace soundness {
namespace N { struct X {}; }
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

static_assert(!BoxFour<N::X>);
static_assert(!ViaWrapper<N::X>);
static_assert(MatchSibling<N::X>::v == 1);
static_assert(sizeof(DtorBox<Box<N::X>>) == 1);
}
