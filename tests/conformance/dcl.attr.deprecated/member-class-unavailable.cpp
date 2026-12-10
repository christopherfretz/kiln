// [dcl.attr.deprecated]/4, [temp.inst], [class.friend] (WP-4982):
// `__attribute__((unavailable))` on member classes and member class templates
// of a class template is carried onto instantiated member declarations and
// diagnosed on type-names, template-ids, and friend tags, while suppressed
// inside an `unavailable` context.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 25:25 error "'I<char>' is unavailable: in"
//@ diag: 21:63 note "'I<char>' has been explicitly marked unavailable here"
//@ diag: 26:34 error "'I<char>' is unavailable: in"
//@ diag: 21:63 note "'I<char>' has been explicitly marked unavailable here"
//@ diag: 27:25 error "'N' is unavailable: nc"
//@ diag: 22:45 note "'N' has been explicitly marked unavailable here"
//@ diag: 28:18 error "'N' is unavailable: nc"
//@ diag: 22:45 note "'N' has been explicitly marked unavailable here"
//@ diag: 30:9 error "'N' is unavailable: nc"
//@ diag: 22:45 note "'N' has been explicitly marked unavailable here"
//@ diag: 31:9 error "'I<char>' is unavailable: in"
//@ diag: 21:63 note "'I<char>' has been explicitly marked unavailable here"
template<class T> struct O {
  template<class U> struct __attribute__((unavailable("in"))) I {};
  struct __attribute__((unavailable("nc"))) N {};
};
struct S {
  friend struct O<int>::I<char>;
  friend struct O<int>::template I<char>;
  friend struct O<int>::N;
  friend O<int>::N;
};
O<int>::N* p1;
O<int>::I<char>* p2;

struct __attribute__((unavailable)) UnavailS {
  friend struct O<int>::I<char>;
  friend struct O<int>::template I<char>;
  friend struct O<int>::N;
  friend O<int>::N;
  O<int>::N* m1;
  O<int>::I<char>* m2;
};
