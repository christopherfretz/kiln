// The places a type trait can be named in a template (WP-5832, WP-5869).
// Each has its own classes, so that no answer helps another. The includer
// defines TRAIT(Z, W): the trait over the abstract class Z, which no
// expression may create ([class.abstract]/3), and W, whose conversion function
// returns it; it may name P and F, which take a Z by reference. MEMBER is a member of Z: with X the implicit destructor of Z is
// not trivial and its exception specification is computed when it is needed;
// without one it is trivial. `n` is 1 for true, 2 for false.
#define CLASSES                                                               \
  struct X {                                                                  \
    X() noexcept;                                                             \
    X(const X &) noexcept;                                                    \
    X &operator=(const X &) noexcept;                                         \
    ~X() noexcept;                                                            \
  };                                                                          \
  struct Z { MEMBER virtual void f() = 0; };                                  \
  struct W { operator Z() noexcept; };                                        \
  struct P { P(const Z &) noexcept; };                                        \
  struct F { void operator()(const Z &) noexcept; };

namespace variable_template { CLASSES
template <class T> constexpr int v = TRAIT(Z, W) ? 1 : 2;
constexpr int n = v<int>; }
namespace constexpr_if { CLASSES
template <class T> constexpr int f() { if constexpr (TRAIT(Z, W)) return 1; else return 2; }
constexpr int n = f<int>(); }
namespace return_value { CLASSES
template <class T> constexpr int f() { return TRAIT(Z, W) ? 1 : 2; }
constexpr int n = f<int>(); }
namespace static_member { CLASSES
template <class T> struct Q { static constexpr int m = TRAIT(Z, W) ? 1 : 2; };
constexpr int n = Q<int>::m; }
namespace enumerator { CLASSES
template <class T> struct Q { enum { m = TRAIT(Z, W) ? 1 : 2 }; };
constexpr int n = Q<int>::m; }
namespace concept_definition { CLASSES
template <class T> concept K = TRAIT(Z, W);
constexpr int n = K<int> ? 1 : 2; }
namespace noexcept_specifier { CLASSES
template <class T> void g() noexcept(TRAIT(Z, W));
constexpr int n = noexcept(g<int>()) ? 1 : 2; }
namespace default_argument { CLASSES
template <class T, bool B = TRAIT(Z, W)> struct Q { static constexpr int m = B ? 1 : 2; };
constexpr int n = Q<int>::m; }
namespace template_argument { CLASSES
template <bool B> struct Bo { static constexpr int m = B ? 1 : 2; };
template <class T> constexpr int f() { return Bo<TRAIT(Z, W)>::m; }
constexpr int n = f<int>(); }
namespace array_bound { CLASSES
template <class T> constexpr int f() { char a[TRAIT(Z, W) ? 1 : 2] = {}; return sizeof(a); }
constexpr int n = f<int>(); }
namespace member_function { CLASSES
template <class T> struct Q { constexpr int m() const { return TRAIT(Z, W) ? 1 : 2; } };
constexpr int n = Q<int>().m(); }
namespace generic_lambda { CLASSES
constexpr int n = [](auto) { return TRAIT(Z, W) ? 1 : 2; }(0); }
namespace use_between { CLASSES
template <class T> constexpr int v = TRAIT(Z, W) ? 1 : 2;
constexpr int o = TRAIT(Z, W) ? 1 : 2;
constexpr int n = v<int>; }
namespace outside { CLASSES
constexpr int n = TRAIT(Z, W) ? 1 : 2; }
namespace dependent { CLASSES
template <class A, class B> constexpr int v = TRAIT(A, B) ? 1 : 2;
constexpr int n = v<Z, W>; }
namespace dependent_branch { CLASSES
template <class A, class B> constexpr int f() { if constexpr (TRAIT(A, B)) return 1; else return 2; }
constexpr int n = f<Z, W>(); }

static_assert(variable_template::n == 2);
static_assert(constexpr_if::n == 2);
static_assert(return_value::n == 2);
static_assert(static_member::n == 2);
static_assert(enumerator::n == 2);
static_assert(concept_definition::n == 2);
static_assert(noexcept_specifier::n == 2);
static_assert(default_argument::n == 2);
static_assert(template_argument::n == 2);
static_assert(array_bound::n == 2);
static_assert(member_function::n == 2);
static_assert(generic_lambda::n == 2);
static_assert(use_between::n == 2);
static_assert(outside::n == 2);
static_assert(dependent::n == 2);
static_assert(dependent_branch::n == 2);
#undef CLASSES
#undef TRAIT
#undef MEMBER
