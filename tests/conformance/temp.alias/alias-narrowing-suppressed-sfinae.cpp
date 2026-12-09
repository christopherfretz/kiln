// [temp.alias]/2, [temp.arg.nontype]/2, [dcl.init.list]/7 (WP-4828): an
// alias-template substitution that produces a SFINAE-failure-class diagnostic
// (such as `-Wc++11-narrowing`) is not cached in `alias_cache` even when
// suppressed with `-Wno-c++11-narrowing`, so later SFINAE contexts (concepts
// and overload resolution) still observe the substitution failure instead of
// replaying a cached recovered result, matching clang 19 and 22.
//@ verify
//@ args: -Wno-c++11-narrowing
// expected-no-diagnostics

template <int N> struct Box { using type = int; };
template <class T> using A = typename Box<T::value>::type;
struct Big { static constexpr long long value = 1099511627776LL; };
A<Big> a1;
A<Big> a2;
A<Big> a3;

template <class T> concept HasA = requires { typename A<T>; };
static_assert(!HasA<Big>);

template <class T, class = A<T>> constexpr int f(int) { return 1; }
template <class T> constexpr int f(...) { return 2; }
static_assert(f<Big>(0) == 2);
