// The places a type trait TRAIT can be named in a template (WP-5832). Each
// has its own classes, so that no answer helps another: the conversion
// function of W returns the abstract class Z, which no expression may
// create ([class.abstract]/3), so a trait that asks about the conversion
// answers false. `n` is 1 for true, 2 for false.
#define CLASSES                                                               \
  struct X {                                                                  \
    X() noexcept;                                                             \
    X(const X &) noexcept;                                                    \
    X &operator=(const X &) noexcept;                                         \
    ~X() noexcept;                                                            \
  };                                                                          \
  struct Z { X x; virtual void f() = 0; };                                    \
  struct W { operator Z() noexcept; };                                        \
  struct P { P(const Z &) noexcept; };                                        \
  struct F { void operator()(const Z &) noexcept; };

namespace variable_template { CLASSES
template <class T> constexpr int v = TRAIT ? 1 : 2;
constexpr int n = v<int>; }
namespace constexpr_if { CLASSES
template <class T> constexpr int f() { if constexpr (TRAIT) return 1; else return 2; }
constexpr int n = f<int>(); }
namespace return_value { CLASSES
template <class T> constexpr int f() { return TRAIT ? 1 : 2; }
constexpr int n = f<int>(); }
namespace static_member { CLASSES
template <class T> struct Q { static constexpr int m = TRAIT ? 1 : 2; };
constexpr int n = Q<int>::m; }
namespace enumerator { CLASSES
template <class T> struct Q { enum { m = TRAIT ? 1 : 2 }; };
constexpr int n = Q<int>::m; }
namespace concept_definition { CLASSES
template <class T> concept K = TRAIT;
constexpr int n = K<int> ? 1 : 2; }
namespace noexcept_specifier { CLASSES
template <class T> void g() noexcept(TRAIT);
constexpr int n = noexcept(g<int>()) ? 1 : 2; }
namespace default_argument { CLASSES
template <class T, bool B = TRAIT> struct Q { static constexpr int m = B ? 1 : 2; };
constexpr int n = Q<int>::m; }
namespace template_argument { CLASSES
template <bool B> struct Bo { static constexpr int m = B ? 1 : 2; };
template <class T> constexpr int f() { return Bo<TRAIT>::m; }
constexpr int n = f<int>(); }
namespace array_bound { CLASSES
template <class T> constexpr int f() { char a[TRAIT ? 1 : 2] = {}; return sizeof(a); }
constexpr int n = f<int>(); }
namespace member_function { CLASSES
template <class T> struct Q { constexpr int m() const { return TRAIT ? 1 : 2; } };
constexpr int n = Q<int>().m(); }
namespace generic_lambda { CLASSES
constexpr int n = [](auto) { return TRAIT ? 1 : 2; }(0); }
namespace use_between { CLASSES
template <class T> constexpr int v = TRAIT ? 1 : 2;
constexpr int o = TRAIT ? 1 : 2;
constexpr int n = v<int>; }
namespace outside { CLASSES
constexpr int n = TRAIT ? 1 : 2; }
#undef CLASSES
