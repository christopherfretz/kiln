// [class.base.init]/7, [dcl.init.aggr]/4: a braced mem-initializer of an
// aggregate base initializes the elements of that base, which are complete
// objects: the member `n`, whose class has a virtual base, is made by its
// complete-object constructor. kiln took the base-object constructor for the
// first element and refused the program, "base class not in the layout"
// (WP-5869).
//@ std: c++17
//@ expect: run
//@ stdout: 7 7 7
extern "C" int printf(const char *, ...);
struct V { int v; V() : v(7) {} };
struct N : virtual V { int n; N(int i) : n(i) {} };
struct H { N n; };
struct Direct : H { Direct(int i) : H{i} {} };
struct Nested : H { Nested(int i) : H{{i}} {} };
struct Virt : virtual H { Virt(int i) : H{i} {} };
template <class T> T *dirty() { static unsigned char b[sizeof(T)]; for (auto &x : b) x = 0x55; return reinterpret_cast<T *>(b); }
void *operator new(__SIZE_TYPE__, void *p, int) noexcept { return p; }
int main() {
  auto *a = new (dirty<Direct>(), 0) Direct(1);
  auto *b = new (dirty<Nested>(), 0) Nested(1);
  auto *c = new (dirty<Virt>(), 0) Virt(1);
  printf("%d %d %d\n", a->n.v, b->n.v, c->n.v);
}
