// [over.ics.list]/10 with [dcl.init.ref]/4 (CWG2352): the conversion sequence of `{q}`
// to a reference whose referee is similar to the type of `q` is that of binding to `q`,
// as clang's `TryListConversion`. kiln ranked it as a temporary, so an rvalue reference
// that cannot bind to `q` was chosen or made the call ambiguous (WP-6525).
//@ expect: run
//@ std: c++20
//@ stdout: 122222 12
extern "C" int printf(const char *, ...);
int a(const int *const &) { return 1; }
int a(const int *const &&) { return 2; }
int b(const int *const &&) { return 1; }
int b(const void *const &) { return 2; }
int c(const int *const &&) { return 1; }
int c(const int *) { return 2; }
int d(const int *const &) { return 1; }
int d(int *const &) { return 2; }
int e(const int *const *const &) { return 1; }
int e(int *const *const &) { return 2; }
int f(const int *&) { return 1; }
int f(...) { return 2; }
int main() {
  int *q = nullptr;
  int **p = &q;
  printf("%d%d%d%d%d%d ", a({q}), b({q}), c({q}), d({q}), e({p}), a({static_cast<int *&&>(q)}));
  printf("%d%d\n", a({q}), f(q));
}
