//@ expect: compile-ok
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: subst-var-init-and-constexpr-body-controls-and-boundary.refs
// WP-4996: Additional positive controls (provider with two plain format
// overloads, noexcept target with plain noexcept member, libstdc++-shaped
// declval over two helper overloads, single-template declval-like helper) and
// the P2 boundary pin (member typedef of another class named through class
// parameters only).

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
struct remove_cv {
  using type = T;
};
template <class T>
struct remove_cv<const T> {
  using type = T;
};
template <class T>
using decay_t = typename remove_cv<typename remove_ref<T>::type>::type;

// --- 1. Positive R1 controls ---

struct OutStream {};
struct StrView {};

template <class S, S>
struct SameDecl;

template <class T, class Enable = void>
struct MultiOverloadProvider {};
template <>
struct MultiOverloadProvider<int> {
  static void format(const int &, OutStream &, StrView);
};
template <class P>
struct MultiOverloadProvider<P *> {
  static void format(P *const &, OutStream &, StrView);
  static void format(int);
};

template <class T>
struct HasMultiProvider {
  using Decayed = decay_t<T>;
  typedef void (*Sig)(const Decayed &, OutStream &, StrView);
  template <class U>
  static char test(SameDecl<Sig, &U::format> *);
  template <class U>
  static double test(...);
  static bool const value =
      (sizeof(test<MultiOverloadProvider<Decayed>>(0)) == 1);
};
template <class T>
struct UseMultiProvider : IC<bool, HasMultiProvider<T>::value> {};
static_assert(UseMultiProvider<const int &>::value);
static_assert(UseMultiProvider<char *const &>::value);
static_assert(!UseMultiProvider<long>::value);

// noexcept target signature with a plain noexcept member function
template <class T>
struct NtProv {};
template <>
struct NtProv<int> {
  static void f() noexcept;
};
template <>
struct NtProv<long> {
  static void f();
};
template <class T>
struct HasNtMember {
  using Sig = void (*)() noexcept;
  template <class U>
  static char test(SameDecl<Sig, &U::f> *);
  template <class U>
  static double test(...);
  static bool const value = (sizeof(test<NtProv<T>>(0)) == 1);
};
template <class T>
struct UseNtMember : IC<bool, HasNtMember<T>::value> {};
static_assert(UseNtMember<int>::value);
static_assert(!UseNtMember<long>::value);

// --- 2. Positive R2 controls ---

struct Tag {};

// libstdc++-shaped declval: auto dv() noexcept -> decltype(dv_helper<T>(0))
template <class T, class U = T &&>
U dv_helper(int);
template <class T>
T dv_helper(long);
template <class T>
auto libstd_dv() noexcept -> decltype(dv_helper<T>(0));

struct NtFunctor {
  unsigned long operator()(int) const noexcept;
};
struct ThrowFunctor {
  unsigned long operator()(long) const;
};

template <class F, class... A>
constexpr bool call_nt_libstd(Tag) {
  return noexcept(libstd_dv<F>()(libstd_dv<A>()...));
}
template <class F, class... A>
struct UseLibstdCallNt : IC<bool, call_nt_libstd<F, A...>(Tag{})> {};
static_assert(UseLibstdCallNt<const NtFunctor &, const int &>::value);
static_assert(!UseLibstdCallNt<const ThrowFunctor &, const long &>::value);

// Single-template helper returning T&& via decltype/EI
template <class T>
auto single_g() noexcept -> decltype(declval<typename EI<true, T>::type>());
struct BothFunctor {
  void operator()(int) const noexcept;
  void operator()(long) const noexcept;
};
template <class F, class T>
constexpr bool call_nt_single_g(Tag) {
  return noexcept(declval<F>()(single_g<T>()));
}
template <class T>
struct UseSingleG : IC<bool, call_nt_single_g<const BothFunctor &, T>(Tag{})> {};
static_assert(UseSingleG<int>::value);
static_assert(UseSingleG<long>::value);

// --- 3. P2 boundary pin ---
// Member typedef of another class named through class parameters only. The
// `VarInit` key withholds (WP-5058): `test`'s class has a missed extent.
template <class T>
struct BoundaryProv {
  using sel = typename CondT<noexcept(WrapCtor<T>()), int, long>::type;
};
template <class T>
struct HasBoundaryTypedef {
  static char test(typename BoundaryProv<T>::sel *);
  static double test(...);
  static const bool value = sizeof(test(static_cast<int *>(nullptr))) == 1;
};
template <class T>
struct UseBoundaryTypedef : IC<bool, HasBoundaryTypedef<T>::value> {};
static_assert(UseBoundaryTypedef<int>::value);
static_assert(!UseBoundaryTypedef<long>::value);
