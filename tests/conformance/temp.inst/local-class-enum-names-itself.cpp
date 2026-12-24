// [temp.inst]/3 with CWG1484: a member enumeration of a local class is
// defined with the function template's or generic lambda's instantiation,
// scoped or not, and the values of its enumerators name it. WP-5944.
//@ std: c++23
//@ expect: compile-ok
//@ strict-diags
template <class E> constexpr int plus5(E e) { return int(e) + 5; }
#define LOCAL(HEAD, ...)                                                      \
  struct L {                                                                  \
    HEAD {                                                                    \
      X = 1, Ptr = sizeof(M *), Qual = int(M::X) + 3 __VA_OPT__(, ) __VA_ARGS__ \
    };                                                                        \
  };                                                                          \
  return L()
#define COMPLETE                                                              \
  Size = sizeof(M) + sizeof(T), Fn = int(M(5)), Cast = int(static_cast<M>(6)), \
  Call = plus5(M(4))
template <class T> auto unscoped() { LOCAL(enum M); }
template <class T> auto fixed() { LOCAL(enum M : int, COMPLETE); }
template <class T> auto scoped() { LOCAL(enum class M, COMPLETE); }
template <class T> auto uchar() { LOCAL(enum class M : unsigned char, COMPLETE); }
auto lam_unscoped = [](auto t) { LOCAL(enum M); };
auto lam_fixed = [](auto t) { using T = decltype(t); LOCAL(enum M : int, COMPLETE); };
auto lam_scoped = [](auto t) { using T = decltype(t); LOCAL(enum class M, COMPLETE); };
template <class L> constexpr bool named = int(L::M::Ptr) == sizeof(void *) && int(L::M::Qual) == 4;
template <class L, int N> constexpr bool all = named<L> && int(L::M::Size) == N + sizeof(int)
    && int(L::M::Fn) == 5 && int(L::M::Cast) == 6 && int(L::M::Call) == 9;
static_assert(named<decltype(unscoped<int>())> && named<decltype(lam_unscoped(1))>);
static_assert(all<decltype(fixed<int>()), 4> && all<decltype(scoped<int>()), 4>);
static_assert(all<decltype(uchar<int>()), 1>);
static_assert(all<decltype(lam_fixed(1)), 4> && all<decltype(lam_scoped(1)), 4>);
