// clang's `availability` attribute (WP-4306) on each kind of declaration,
// for the target's platform at android30: `unavailable`, `obsoleted` at
// or before 30 and `strict` with a later `introduced` make a use an
// error; `deprecated` at or before 30 a warning; a later `introduced`
// (not strict), a later `deprecated` and another platform nothing. The
// message follows " - "; an enumerator has its enumeration's, a typedef
// that is available its class's, a specialization its template's.
//@ expect: compile-fail
//@ args: --target=aarch64-linux-android30
//@ strict-diags
//@ diag: 62:60 warning "'S' is deprecated: first deprecated in Android 30"
//@ diag: 53:62 note "'S' has been explicitly marked deprecated here"
//@ diag: 66:3 error "'f_unavail' is unavailable: not available on Android"
//@ diag: 43:6 note "'f_unavail' has been explicitly marked unavailable here"
//@ diag: 66:16 error "'f_obs' is unavailable: obsoleted in Android 29"
//@ diag: 44:6 note "'f_obs' has been explicitly marked unavailable here"
//@ diag: 66:25 warning "'f_dep' is deprecated: first deprecated in Android 24"
//@ diag: 45:6 note "'f_dep' has been explicitly marked deprecated here"
//@ diag: 66:61 error "'f_strict' is unavailable: introduced in Android 31 android"
//@ diag: 48:6 note "'f_strict' has been explicitly marked unavailable here"
//@ diag: 66:73 warning "'f_msg' is deprecated: first deprecated in Android 21 - use g"
//@ diag: 49:6 note "'f_msg' has been explicitly marked deprecated here"
//@ diag: 67:11 error "'v_obs' is unavailable: obsoleted in Android 30"
//@ diag: 52:5 note "'v_obs' has been explicitly marked unavailable here"
//@ diag: 68:3 warning "'S' is deprecated: first deprecated in Android 30"
//@ diag: 53:62 note "'S' has been explicitly marked deprecated here"
//@ diag: 68:10 warning "'m' is deprecated: first deprecated in Android 1.2.3"
//@ diag: 55:8 note "'m' has been explicitly marked deprecated here"
//@ diag: 68:23 error "'fld' is unavailable: not available on Android"
//@ diag: 54:7 note "'fld' has been explicitly marked unavailable here"
//@ diag: 69:9 error "'e1' is unavailable: not available on Android"
//@ diag: 57:58 note "'E' has been explicitly marked unavailable here"
//@ diag: 69:22 warning "'f1' is deprecated: first deprecated in Android 22"
//@ diag: 58:16 note "'f1' has been explicitly marked deprecated here"
//@ diag: 70:3 error "'Td' is unavailable: not available on Android - gone"
//@ diag: 60:11 note "'Td' has been explicitly marked unavailable here"
//@ diag: 70:26 warning "'Tb' is deprecated: first deprecated in Android 30"
//@ diag: 53:62 note "'S' has been explicitly marked deprecated here"
//@ diag: 71:3 error "'tf<int>' is unavailable: obsoleted in Android 12"
//@ diag: 63:25 note "'tf<int>' has been explicitly marked unavailable here"
//@ diag: 72:12 warning "'ns' is deprecated: first deprecated in Android 29.1"
//@ diag: 64:82 note "'ns' has been explicitly marked deprecated here"
void f_unavail() __attribute__((availability(android, unavailable)));
void f_obs() __attribute__((availability(android, obsoleted=29)));
void f_dep() __attribute__((availability(android, deprecated=24)));
void f_future_dep() __attribute__((availability(android, deprecated=31)));
void f_intro() __attribute__((availability(android, introduced=31)));
void f_strict() __attribute__((availability(android, strict, introduced=31)));
void f_msg() __attribute__((availability(android, deprecated=21, message="use g")));
void f_ios() __attribute__((availability(ios, unavailable)));
void f_now() __attribute__((availability(android, introduced=30, deprecated=30.1)));
int v_obs __attribute__((availability(android, obsoleted=30)));
struct __attribute__((availability(android, deprecated=30))) S {
  int fld __attribute__((availability(android, unavailable)));
  void m() __attribute__((availability(android, deprecated=1.2.3)));
};
enum __attribute__((availability(android, unavailable))) E { e1 };
enum class F { f1 __attribute__((availability(android, deprecated=22))) };
struct T {};
typedef T Td __attribute__((availability(android, unavailable, message="gone")));
using Ta [[clang::availability(android, introduced=30)]] = T;
using Tb [[clang::availability(android, introduced=30)]] = S;
template <class X> void tf(X) __attribute__((availability(android, obsoleted=12)));
namespace __attribute__((availability(android, introduced=20, deprecated=29_1))) ns { int k; }
int use() {
  f_unavail(); f_obs(); f_dep(); f_future_dep(); f_intro(); f_strict(); f_msg(); f_ios(); f_now();
  int a = v_obs;
  S s; s.m(); (void)s.fld;
  (void)e1; (void)F::f1;
  Td t; Ta *p = nullptr; Tb *q = nullptr;
  tf(1);
  return ns::k + a;
}
