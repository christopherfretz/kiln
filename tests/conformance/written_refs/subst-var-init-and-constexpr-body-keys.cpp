//@ expect: compile-ok
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: subst-var-init-and-constexpr-body-keys.refs
// WP-4996: SubstKind::VarInit and SubstKind::ConstexprBody keys close
// dependent-value accounts on traits whose static member initializers probe
// overload resolution (sizeof(test<T>(nullptr)) == 1) or whose base-clauses
// call dependent constexpr helpers (noexcept(...)), while failing closed when
// an initializer or constexpr body depends on unrecorded evaluation.

template <class T, T v>
struct IC {
  static constexpr T value = v;
};
template <bool B, class T = void>
struct EI {};
template <class T>
struct EI<true, T> {
  using type = T;
};

template <class T>
T &&declval() noexcept;

// --- Shape 1: static member SFINAE probe (success and failure, cold and warm) ---
struct Stream {};
Stream &operator<<(Stream &, int);

template <class T>
struct has_stream {
  template <class U>
  static char test(decltype(declval<Stream &>() << declval<U>(), 0) *);
  template <class U>
  static double test(...);
  static bool const value = (sizeof(test<T>(static_cast<int *>(nullptr))) == 1);
};

template <class T>
struct uses_stream : IC<bool, has_stream<T>::value> {};

// Deferred inline constexpr static member form.
template <class T>
struct has_stream_ce {
  template <class U>
  static char test(decltype(declval<Stream &>() << declval<U>(), 0) *);
  template <class U>
  static double test(...);
  static constexpr bool value = (sizeof(test<T>(static_cast<int *>(nullptr))) == 1);
};

template <class T>
struct uses_stream_ce : IC<bool, has_stream_ce<T>::value> {};

// Variable template form.
template <class T>
inline constexpr bool has_stream_v = has_stream<T>::value;

template <class T>
struct uses_stream_v : IC<bool, has_stream_v<T>> {};

// Warm instantiation before uses_stream<long>.
constexpr bool warm_stream_long = has_stream<long>::value;

struct NoStream {};

template <class T, typename EI<uses_stream<T>::value>::type * = nullptr>
int pick_stream(T) {
  return 1;
}
template <class T, typename EI<!uses_stream<T>::value>::type * = nullptr>
int pick_stream(T) {
  return 2;
}

int s_ok = pick_stream(1);
int s_fail = pick_stream(NoStream{});
int s_warm = pick_stream(1L);
static_assert(uses_stream_ce<int>::value);
static_assert(!uses_stream_ce<NoStream>::value);
static_assert(uses_stream_v<int>::value);
static_assert(!uses_stream_v<NoStream>::value);

// --- Shape 2: constexpr helper calling noexcept(...) (0/1/2 args, throwing/nothrow) ---
struct InvokeTag {};

template <class Fn, class... Args>
constexpr bool call_is_nt(InvokeTag) {
  return noexcept(declval<Fn>()(declval<Args>()...));
}

template <class Fn, class... Args>
struct call_is_nothrow : IC<bool, call_is_nt<Fn, Args...>(InvokeTag{})> {};

struct NoThrowFn {
  void operator()(int) const noexcept;
};
struct ThrowFn {
  void operator()(int) const;
};
struct ZeroArgNt {
  void operator()() const noexcept;
};
struct TwoArgNt {
  void operator()(int, double) const noexcept;
};

static_assert(call_is_nothrow<NoThrowFn, int>::value);
static_assert(!call_is_nothrow<ThrowFn, int>::value);
static_assert(call_is_nothrow<ZeroArgNt>::value);
static_assert(call_is_nothrow<TwoArgNt, int, double>::value);

// --- Fail-closed controls ---
// 1. Callee inside noexcept(...) has a dependent noexcept(expr) specifier.
template <class T>
struct DepNoexcept {
  void operator()(int) const noexcept(sizeof(T) == 4);
};
static_assert(call_is_nothrow<DepNoexcept<int>, int>::value);

// 2. Constexpr helper with a discarded if-constexpr branch.
template <class T>
constexpr bool if_ce_helper() {
  if constexpr (sizeof(T) == 4) {
    return sizeof(has_stream<T>::template test<T>(nullptr)) == 1;
  } else {
    return sizeof(has_stream<T>::template test<T>(nullptr)) == 1;
  }
}
template <class T>
struct uses_if_ce : IC<bool, if_ce_helper<T>()> {};
static_assert(uses_if_ce<int>::value);

// 3. Static member initializer calling a dependent constexpr constructor.
template <class T>
struct DepCtor {
  int k;
  constexpr DepCtor()
      : k(sizeof(has_stream<T>::template test<T>(nullptr)) == 1 ? 1 : 0) {}
};
template <class T>
struct has_ctor_init {
  static constexpr bool value = DepCtor<T>{}.k == 1;
};
template <class T>
struct uses_ctor_init : IC<bool, has_ctor_init<T>::value> {};
static_assert(uses_ctor_init<int>::value);
