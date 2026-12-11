// [temp.alias]/2, [temp.arg.nontype]/2 (WP-4828): an alias-template
// substitution that diagnoses a hard error with recovery (such as a narrowing
// non-type template argument conversion) is not cached in `alias_cache`, so
// every ill-formed use diagnoses the error, matching clang 19 and 22.
//@ verify

template <int N> struct Box { using type = int; };
template <class T> using A = typename Box<T::value>::type; // expected-error 2 {{non-type template argument evaluates to 1099511627776, which cannot be narrowed to type 'int'}}
struct Big { static constexpr long long value = 1099511627776LL; };
A<Big> a1; // expected-note {{in instantiation of template type alias 'A' requested here}}
A<Big> a2; // expected-note {{in instantiation of template type alias 'A' requested here}}
