// Clang 19 checks the alias inside its instantiation frame. WP-4486.
//@ expect: compile-fail
//@ args: --target=aarch64-linux-android30
//@ requires: clang<22
//@ strict-diags
//@ diag: 14:9 error "'A' is unavailable: not available on Android"
//@ diag: 14:9 note "in instantiation of template type alias 'A' requested here"
//@ diag: 11:25 note "'A' has been explicitly marked unavailable here"

namespace acme {
template<class T> using A __attribute__((availability(android, unavailable))) = T;
}
int use_local() {
  acme::A<int> a = 1;
  return a;
}
