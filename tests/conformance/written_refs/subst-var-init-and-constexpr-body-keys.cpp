//@ expect: compile-ok
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: subst-var-init-and-constexpr-body-keys.refs
// WP-4996: Positive Stage-1 reductions for SubstKind::VarInit (R1 sizeof
// probe) and SubstKind::ConstexprBody (R2 noexcept of a fixed functor call),
// covering partial-specialization providers, explicit-specialization functors,
// missing-provider attempt-edge delegation, and warm-path reads.

template <class T, T v>
struct IC {
  static constexpr T value = v;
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
struct remove_ref<T &&> {
  using type = T;
};
template <class T>
struct remove_cv {
  using type = T;
};
template <class T>
struct remove_cv<const T> {
  using type = T;
};
template <class T>
using decay_t = typename remove_cv<typename remove_ref<T>::type>::type;

template <class T>
T &&declval() noexcept;

// --- R1: has_format_provider / uses_format_provider ---
template <class T, T>
struct SameType;

struct OutStream {};
struct StrView {};

template <class T, class Enable = void>
struct format_provider;

template <>
struct format_provider<int> {
  static void format(const int &, OutStream &, StrView);
};

template <class P>
struct format_provider<P *> {
  static void format(P *const &, OutStream &, StrView);
};

struct Missing {};

template <class T>
class has_format_provider {
 public:
  using Decayed = decay_t<T>;
  typedef void (*Sig)(const Decayed &, OutStream &, StrView);

  template <class U>
  static char test(SameType<Sig, &U::format> *);
  template <class U>
  static double test(...);

  static bool const value =
      (sizeof(test<format_provider<Decayed>>(0)) == 1);
};

template <class T>
struct uses_format_provider : IC<bool, has_format_provider<T>::value> {};

template <class T>
struct uses_format_provider2 : IC<bool, has_format_provider<T>::value> {};

// Warm path: form test<format_provider<int>> from an unrelated use before
// has_format_provider<const int &>::value is evaluated.
using PreFormedTest =
    decltype(has_format_provider<const int &>::template test<
             format_provider<int>>(0));

// Pointer (partial specialization), integer (explicit specialization + warm
// test specialization), and missing provider (attempt-edge delegation).
static_assert(uses_format_provider<const char *const &>::value);
static_assert(uses_format_provider<const int &>::value);
static_assert(!uses_format_provider<const Missing &>::value);

// Warm path: second read of the same traits.
static_assert(uses_format_provider2<const char *const &>::value);
static_assert(uses_format_provider2<const int &>::value);
static_assert(!uses_format_provider2<const Missing &>::value);

// --- R2: libstdc++ 14 __call_is_nt / __call_is_nothrow reduction ---
struct InvokeOther {};

template <class Fn, class... Args>
constexpr bool call_is_nt(InvokeOther) {
  return noexcept(declval<Fn>()(declval<Args>()...));
}

template <class Fn, class... Args>
struct call_is_nothrow : IC<bool, call_is_nt<Fn, Args...>(InvokeOther{})> {};

template <class Fn, class... Args>
struct call_is_nothrow2 : IC<bool, call_is_nt<Fn, Args...>(InvokeOther{})> {};

template <class T>
struct Hash;

template <>
struct Hash<int> {
  unsigned long operator()(int) const noexcept;
};

template <>
struct Hash<long> {
  unsigned long operator()(long) const;
};

struct ZeroArgNt {
  void operator()() const noexcept;
};

struct TwoArgNt {
  int operator()(int, double) const noexcept;
};

static_assert(call_is_nothrow<const Hash<int> &, const int &>::value);
static_assert(!call_is_nothrow<const Hash<long> &, const long &>::value);
static_assert(call_is_nothrow<ZeroArgNt>::value);
static_assert(call_is_nothrow<TwoArgNt, int, double>::value);

// Warm path: second read of the same constexpr-body traits.
static_assert(call_is_nothrow2<const Hash<int> &, const int &>::value);
static_assert(!call_is_nothrow2<const Hash<long> &, const long &>::value);
