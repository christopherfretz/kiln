// [temp.alias]/2, [temp.arg.nontype]/2, [dcl.init.list]/7 (WP-4828): an
// alias-template substitution that produces a SFINAE-failure-class diagnostic
// (such as `-Wc++11-narrowing`) is not cached in `alias_cache` even when
// downgraded with `-Wno-error=c++11-narrowing`, so every use diagnoses the
// warning and later SFINAE contexts (concepts and overload resolution) still
// observe the substitution failure, matching clang 19 and 22.
//@ verify
//@ args: -Wno-error=c++11-narrowing

template <int N> struct Box { using type = int; };
template <class T> using A = typename Box<T::value>::type; // expected-warning 3 {{non-type template argument evaluates to 1099511627776, which cannot be narrowed to type 'int'}}
struct Big { static constexpr long long value = 1099511627776LL; };
A<Big> a1; // expected-note {{in instantiation of template type alias 'A' requested here}}
A<Big> a2; // expected-note {{in instantiation of template type alias 'A' requested here}}
A<Big> a3; // expected-note {{in instantiation of template type alias 'A' requested here}}

template <class T> concept HasA = requires { typename A<T>; };
static_assert(!HasA<Big>);

template <class T, class = A<T>> constexpr int f(int) { return 1; }
template <class T> constexpr int f(...) { return 2; }
static_assert(f<Big>(0) == 2);
