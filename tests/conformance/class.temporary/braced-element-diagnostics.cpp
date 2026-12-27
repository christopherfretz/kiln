// [dcl.init.general]/16.6.1, [class.temporary]: `C{C{x}}` is one expression
// from `C` to its `}` for the messages too: they name its begin, not its
// element's, a discarded one is reported, and one written with `const C` is
// const (WP-6087).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 26:28 warning "returning reference to local temporary object"
//@ diag: 27:27 warning "returning reference to local temporary object"
//@ diag: 28:30 warning "returning reference to local temporary object"
//@ diag: 32:12 warning "temporary whose address is used as value of local variable 'q' will be destroyed at the end of the full-expression"
//@ diag: 34:3 error "'this' argument to member function 'change' has type 'CC' (aka 'const C'), but function is not marked const"
//@ diag: 23:8 note "'change' declared here"
//@ diag: 35:3 error "type 'C' does not provide a call operator"
//@ diag: 30:3 warning "expression result unused"
//@ diag: 31:3 warning "expression result unused"
struct C {
  int n;
  C(int = 0);
  C(const C &);
  ~C();
  int *p() [[clang::lifetimebound]];
  void change();
};
typedef const C CC;
const C &parens() { return C{(C{})}; }
const C &plain() { return C{C{}}; }
const int &member() { return C{C{}}.n; }
void f() {
  C{C{}};
  C{(C{})};
  int *q = C{C{}}.p();
  (void)q;
  CC{C{}}.change();
  C{C{}}();
}
