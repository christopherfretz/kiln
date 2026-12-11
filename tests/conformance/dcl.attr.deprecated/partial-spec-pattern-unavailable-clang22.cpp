// [dcl.attr.deprecated]/4, [temp.spec.partial], [class.friend] (WP-4884):
// under clang >= 22, an elaborated-type-specifier naming an unavailable
// partial specialization's injected-class-name diagnoses unavailability with
// the partial specialization's written template arguments. See
// partial-spec-pattern-unavailable.cpp for clang < 22.
//@ expect: compile-fail
//@ strict-diags
//@ requires: clang>=22
//@ diag: 16:25 error "'X<T *>' is unavailable: u"
//@ diag: 15:60 note "'X<T *>' has been explicitly marked unavailable here"
//@ diag: 21:26 error "'Y<T *, 0>' is unavailable"
//@ diag: 20:55 note "'Y<T *, 0>' has been explicitly marked unavailable here"

template<class T> struct X {};
template<class T> struct __attribute__((unavailable("u"))) X<T*> {
  friend void ge(struct X*);
};

template<class T, int N> struct Y {};
template<class T> struct __attribute__((unavailable)) Y<T*, 0> {
  friend void ge2(struct Y*);
};
