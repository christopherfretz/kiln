// [over.ics.list]/9, [over.ics.ref], [dcl.init.ref]/4 (CWG2352): a list whose
// one element is an lvalue of a similar type ranks as the lvalue itself, so
// `const int *const &&` is not viable for `{p}` with `int *p` and does not
// bind to it. It was viable, bound to a converted copy, and won the overloads
// below or made them ambiguous (WP-6441). `{+p}` is a prvalue and binds.
//@ expect: compile-fail
//@ std: c++20
//@ diag: 33:3 error "no matching function for call to 'only'"
//@ diag: 24:6 note "candidate function not viable: expects an rvalue for 1st argument"
//@ diag: 34:3 error "no matching function for call to 'only'"
//@ diag: 24:6 note "candidate function not viable: expects an rvalue for 1st argument"
//@ diag: 35:22 error "rvalue reference to type 'const int *const' cannot bind to lvalue of type 'int *'"
//@ diag: 36:22 error "rvalue reference to type 'const int *const' cannot bind to lvalue of type 'int *const'"
//@ diag: 37:10 error "rvalue reference to type 'const int *const' cannot bind to lvalue of type 'int *'"
//@ diag: 44:3 error "no matching function for call to 'only'"
//@ diag: 24:6 note "candidate function not viable: expects an rvalue for 1st argument"
//@ diag: 45:22 error "rvalue reference to type 'const int *const' cannot bind to lvalue of type 'int *'"
char (&f(const int *const &))[1];
char (&f(const int *const &&))[2];
char (&g(const void *))[1];
char (&g(const int *const &&))[2];
char (&h(const int *))[1];
char (&h(const int *const &&))[2];
void only(const int *const &&);
struct R { const int *const &&r; };

void plain(int *p, int *const c) {
  static_assert(sizeof(f({p})) == 1 && sizeof(f({c})) == 1 && sizeof(f({+p})) == 2, "");
  static_assert(sizeof(g({p})) == 1 && sizeof(g({c})) == 1, "");
  static_assert(sizeof(h({p})) == 1 && sizeof(h({c})) == 1, "");
  only({+p});
  const int *const &&ok = {+p};
  only({p});
  only({c});
  const int *const &&r = {p};
  const int *const &&s{c};
  R m = {{p}};
}

template <class T> void in_template(int *p, int *const c) {
  static_assert(sizeof(f({p})) == 1 && sizeof(f({c})) == 1 && sizeof(f({+p})) == 2, "");
  static_assert(sizeof(g({p})) == 1 && sizeof(g({c})) == 1, "");
  static_assert(sizeof(h({p})) == 1 && sizeof(h({c})) == 1, "");
  only({p});
  const int *const &&r = {p};
}
template void in_template<int>(int *, int *);
