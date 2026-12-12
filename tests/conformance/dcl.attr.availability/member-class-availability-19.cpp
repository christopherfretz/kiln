// [dcl.attr.deprecated]/4, [temp.inst] (WP-4982):
// clang 19 twin of member-class-availability.cpp: platform `availability` on a
// member class or member class template is instantiated with the definition, so
// only uses after completion warn (clang 19 does not diagnose at the point of
// instantiation).
//@ expect: compile-ok
//@ args: --target=aarch64-linux-android30
//@ strict-diags
//@ requires: clang<22
//@ diag: 20:9 warning "'N' is deprecated: first deprecated in Android 20 - av_n"
//@ diag: 15:80 note "'N' has been explicitly marked deprecated here"
//@ diag: 23:9 warning "'I<char>' is deprecated: first deprecated in Android 20 - av_i"
//@ diag: 16:98 note "'I<char>' has been explicitly marked deprecated here"
template<class T> struct O {
  struct __attribute__((availability(android, deprecated=20, message="av_n"))) N {};
  template<class U> struct __attribute__((availability(android, deprecated=20, message="av_i"))) I {};
};
O<int>::N* pn1;
O<int>::N vn;
O<int>::N* pn2;
O<int>::I<char>* pi1;
O<int>::I<char> vi;
O<int>::I<char>* pi2;
