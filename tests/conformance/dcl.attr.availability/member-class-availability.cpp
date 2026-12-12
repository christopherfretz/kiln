// [dcl.attr.deprecated]/4, [temp.inst] (WP-4982):
// Platform `availability` on a member class or member class template of a class
// template is instantiated with the definition (clang `InstantiateClass`), not
// on the forward declaration (`VisitCXXRecordDecl`): pointers before completion
// do not warn, while uses after completion do (and clang 22 also diagnoses a
// member class template specialization at its point of instantiation).
//@ expect: compile-ok
//@ args: --target=aarch64-linux-android30
//@ strict-diags
//@ requires: clang>=22
//@ diag: 23:9 warning "'N' is deprecated: first deprecated in Android 20 - av_n"
//@ diag: 18:80 note "'N' has been explicitly marked deprecated here"
//@ diag: 25:17 warning "'I<char>' is deprecated: first deprecated in Android 20 - av_i"
//@ diag: 19:98 note "'I<char>' has been explicitly marked deprecated here"
//@ diag: 26:9 warning "'I<char>' is deprecated: first deprecated in Android 20 - av_i"
//@ diag: 19:98 note "'I<char>' has been explicitly marked deprecated here"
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
