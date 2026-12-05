// An availability diagnostic can be suppressed when the alias is first
// substituted. A later use must recheck its nested alias. WP-4486.
//@ expect: compile-fail
//@ args: --target=aarch64-linux-android30
//@ strict-diags
//@ diag: 12:19 error "'A' is unavailable: not available on Android"
//@ diag: 11:25 note "'A' has been explicitly marked unavailable here"
//@ diag: 16:19 error "'M' is unavailable: not available on Android"
//@ diag: 14:27 note "'M' has been explicitly marked unavailable here"

template<class T> using A [[clang::availability(android, unavailable)]] = T;
template<class T> using B = A<T>;
template<class T> struct Outer {
  template<class U> using M [[clang::availability(android, unavailable)]] = U;
};
template<class T> using C = typename Outer<T>::template M<int>;

[[clang::availability(android, unavailable)]] void permitted();
void permitted() {
  B<int> first;
  C<int> second;
}
B<int> rejected;
C<int> rejected_member;
