// [dcl.attr.deprecated]/4, [temp.spec.partial], [class.friend] (WP-4884):
// under clang < 22, an elaborated-type-specifier naming an unavailable
// partial specialization's injected-class-name emits no diagnostic. See
// partial-spec-pattern-unavailable-clang22.cpp for clang >= 22.
//@ expect: compile-ok
//@ strict-diags
//@ requires: clang<22

template<class T> struct X {};
template<class T> struct __attribute__((unavailable("u"))) X<T*> {
  friend void ge(struct X*);
};

template<class T, int N> struct Y {};
template<class T> struct __attribute__((unavailable)) Y<T*, 0> {
  friend void ge2(struct Y*);
};
