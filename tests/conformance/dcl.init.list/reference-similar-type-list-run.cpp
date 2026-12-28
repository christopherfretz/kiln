// [dcl.init.list]/3.9, [dcl.init.ref]/4 (CWG2352): `const int *const` is
// reference-related to `int *`, so `const int *const &r = {p};` binds to the
// lvalue p, as `= p` does, and not to a converted copy. Outside a template the
// copy hid a later change of p; in a template the reference was refused, or
// bound to a copy where it is a member or a parameter (WP-6441).
// Each row: outside a template, in a function template, with a dependent type.
//@ expect: run
//@ std: c++14
//@ stdout: ok 45
extern "C" int printf(const char *, ...);
template <class T> struct Ref { T r; };
int through(const int *const &r, int *&p, int *q) { p = q; return *r; }
template <class T> int deduced(const T *const &r, int *&p, int *q) { p = q; return *r; }
struct Member { int f(const int *const &r, int *&p, int *q) { p = q; return *r; } };
struct Holder { const int *const &r; Holder(int *&p) : r{p} {} };

#define ROWS(X, T) \
  X(1, const T *const &r = {p}; p = &b; return *r;) \
  X(2, const T *const &r{p}; p = &b; return *r;) \
  X(3, static const T *const &r = {p}; p = &b; return *r;) \
  X(4, Ref<const T *const &> m = {{p}}; p = &b; return *m.r;) \
  X(5, Ref<const T *const &> m[1] = {{{p}}}; p = &b; return *m[0].r;) \
  X(6, Holder h(p); p = &b; return *h.r;) \
  X(7, return through({p}, p, &b);) \
  X(8, return deduced<T>({p}, p, &b);) \
  X(9, int (*f)(const int *const &, int *&, int *) = through; return f({p}, p, &b);) \
  X(10, return Member().f({p}, p, &b);) \
  X(11, T **pp = &p, *q = &b; const T *const *const &r = {pp}; pp = &q; return **r;) \
  X(12, const T *const &&r = {static_cast<T *&&>(p)}; p = &b; return *r;) \
  X(13, auto f = [](const T *const &r, T *&p, T *q) { p = q; return *r; }; return f({p}, p, &b);) \
  X(14, const T *const &r = {{p}}; p = &b; return *r + 8;) \
  X(15, const T *const &r = {+p}; p = &b; return *r + 8;)
#define PLAIN(N, ...) int p##N(int *p, int &b) { __VA_ARGS__ }
#define TEMPLATE(N, ...) template <class Z> int t##N(int *p, int &b) { __VA_ARGS__ }
#define DEPENDENT(N, ...) template <class T> int d##N(T *p, T &b) { __VA_ARGS__ }
ROWS(PLAIN, int)
ROWS(TEMPLATE, int)
ROWS(DEPENDENT, T)
int good, a = 1, b = 9;
void check(int n, const char *where, int v) {
  if (v == 9) ++good;
  else printf("%d %s: %d\n", n, where, v);
}
#define RUN(N, ...) check(N, "outside", p##N(&a, b)), check(N, "template", t##N<int>(&a, b)), check(N, "dependent type", d##N<int>(&a, b));
int main() {
  ROWS(RUN, int)
  printf("ok %d\n", good);
}
