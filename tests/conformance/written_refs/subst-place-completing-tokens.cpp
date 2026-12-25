// spec/ast.md §18.14.12 "Completions no type names" (WP-5819): a token that
// needs a complete class although no type is written there holds the choice of
// the partial specialization that completes it, at a row of its own or at an
// on-demand `type-query` row. Each function completes a class of its own.
// - `type-query` at the token: `++`, `--`, `[`, `?`, `switch`, a discarded
//   `*`, `asm`.
// - A row of its own: the range-`for` head, the builtin's name, the written
//   type of `__builtin_offsetof` and `__builtin_va_arg`, the operator row of a
//   dependent `++` in an instantiation (one per specialization).
// - A class completed at two tokens has both places; `*p` and `p == q`
//   complete nothing; `p + 1` still refuses the choice (`unswept:hook`).
//@ std: c++20
//@ args: --target=x86_64-unknown-linux-gnu -fkiln-written-ref-keys
//@ written-refs: subst-place-completing-tokens.refs

template <int N> struct tag {};
struct base {};
template <class F> class uf;
template <class A> class uf<A *> : public base {
public:
  int x;
  operator int() const;
};
template <int N> using box = uf<tag<N> *>;

void preinc(box<1> *p) { ++p; }
void postdec(box<2> *p) { p--; }
void subscript(box<3> *p) { (void)p[1]; }
void element(box<4> (&a)[2]) { (void)a[0]; }
void conditional(box<5> *p, base *b, bool c) { (void)(c ? p : b); }
void switched(box<6> &r) { switch (r) { default:; } }
void discarded(volatile box<7> *p) { *p; }
void operand(box<8> &r) { asm("" : : "m"(r)); }

struct view {
  box<10> *begin();
  box<10> *end();
};
void range(view &v) { for (auto &e : v) {} }
void launder(box<11> *p) { (void)__builtin_launder(p); }
unsigned long offset() { return __builtin_offsetof(box<12>, x); }
void variadic(__builtin_va_list v) { (void)__builtin_va_arg(v, box<13>); }

template <class P> void advance(P p) { ++p; }
template void advance(box<20> *);
template void advance(box<21> *);
template <class T> unsigned long offset_in() { return __builtin_offsetof(uf<T *>, x); }
template unsigned long offset_in<tag<22>>();

void twice(box<30> *p) { ++p; (void)p[1]; }
void nothing(box<31> *p, box<31> *q) { (void)*p; (void)(p == q); }
void plus(box<32> *p) { (void)(p + 1); }
