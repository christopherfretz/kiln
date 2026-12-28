// The dump of `is_same<void, void_t<E>>::value` as an alias argument at
// clang compat 19 (spec/ast.md §18.14, WP-5845). The argument has a value and
// is instantiation-dependent through its qualifier. This is the first use of
// `enable_if_t<true, int>` and of `enable_if_t<true, void>`: both must have an
// `alias:` key that is placed where the pattern names the alias, one row of
// `enable_if<true, ..>::type`, and the failed deduction of `P` its own key.
// Reduced from templates/alias/temp.alias-void-t-sfinae.cpp.
//@ std: c++20
//@ requires: clang<22
//@ args: -fkiln-written-ref-keys
//@ written-refs: alias-inst-dependent-value-void-t-compat19.refs
template <class...> using void_t = void;
template <class T, class U> struct is_same { static constexpr bool value = false; };
template <class T> struct is_same<T, T> { static constexpr bool value = true; };
template <bool, class T = void> struct enable_if {};
template <class T> struct enable_if<true, T> { using type = T; };
template <bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;
struct P {};
struct Q { using type = int; };
template <class Y, enable_if_t<is_same<void, void_t<typename Y::type>>::value, int> = 0> char f(Y);
long f(...);
static_assert(sizeof(f(P{})) == sizeof(long));
static_assert(sizeof(f(Q{})) == sizeof(char));
template <class Y, class = enable_if_t<is_same<void, void_t<typename Y::type>>::value>> char g(Y);
long g(...);
static_assert(sizeof(g(P{})) == sizeof(long));
static_assert(sizeof(g(Q{})) == sizeof(char));
