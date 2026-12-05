// A template-id uses the alias's availability, including a cached one.
// Both attribute spellings and an instantiated member alias are checked.
// WP-4486.
//@ expect: compile-fail
//@ args: --target=aarch64-linux-android30
//@ strict-diags
//@ diag: 28:7 error "'A' is unavailable: not available on Android"
//@ diag: 23:25 note "'A' has been explicitly marked unavailable here"
//@ diag: 29:7 error "'A' is unavailable: not available on Android"
//@ diag: 23:25 note "'A' has been explicitly marked unavailable here"
//@ diag: 30:7 error "'B' is unavailable: not available on Android"
//@ diag: 24:25 note "'B' has been explicitly marked unavailable here"
//@ diag: 31:7 warning "'D' is deprecated: first deprecated in Android 28"
//@ diag: 25:25 note "'D' has been explicitly marked deprecated here"
//@ diag: 33:40 error "'B' is unavailable: not available on Android"
//@ diag: 24:25 note "'B' has been explicitly marked unavailable here"
//@ diag: 37:13 error "'A' is unavailable: not available on Android"
//@ diag: 35:27 note "'A' has been explicitly marked unavailable here"
//@ diag: 39:19 error "'B' is unavailable: not available on Android"
//@ diag: 24:25 note "'B' has been explicitly marked unavailable here"

namespace acme {
template<class T> using A __attribute__((availability(android, unavailable))) = T;
template<class T> using B [[clang::availability(android, unavailable)]] = T;
template<class T> using D [[clang::availability(android, deprecated=28)]] = T;
template<class T> using F [[clang::availability(ios, unavailable)]] = T;
}
acme::A<int> gnu_spelling;
acme::A<int> cached;
acme::B<int> scoped_spelling;
acme::D<int> deprecated_alias;
acme::F<int> other_platform;
template<class T> void dependent(acme::B<T>);
template<class T> struct Outer {
  template<class U> using A [[clang::availability(android, unavailable)]] = U;
};
Outer<int>::A<int> member;

template<class T> using Indirect = acme::B<T>;
Indirect<int> substituted;
