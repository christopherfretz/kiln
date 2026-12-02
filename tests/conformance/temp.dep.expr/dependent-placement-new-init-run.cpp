// [expr.new]/23, [temp.dep.expr]/3 (WP-3902): a new-expression in a template
// whose allocated type and initializer are non-dependent (or only
// value-dependent) builds the initializer in the template pattern even when a
// placement argument is dependent, and instantiates cleanly across paren-init,
// list-init, default-init, value-init, default arguments, aggregates, arrays,
// CTAD, `auto`, `constexpr`, and throwing constructors with placement cleanup.
//@ expect: run
//@ std: c++20
//@ strict-diags
//@ stdout: 14 25 30 40 7 8 10 20 31 32 41 42 50 60 70 71 61 70 99 1
extern "C" int printf(const char *, ...);
inline void *operator new(__SIZE_TYPE__, void *p) noexcept { return p; }
inline void *operator new[](__SIZE_TYPE__, void *p) noexcept { return p; }

struct Tag {
  void *buf;
  int *freed;
};
void *operator new(__SIZE_TYPE__, Tag t) noexcept { return t.buf; }
void operator delete(void *, Tag t) noexcept { ++(*t.freed); }

struct X {
  int v;
  constexpr X() : v(30) {}
  constexpr X(int a, int b = 10) : v(a + b) {}
};

struct Agg {
  int a;
  int b;
};

template <class T> struct H2 {
  T v;
  constexpr H2(T x) : v(x) {}
};

struct Thrower {
  int v;
  Thrower(int x) : v(x) {
    if (x < 0) throw 1;
  }
  ~Thrower() {}
};

template <class P> int test_placement(P buf) {
  auto *p1 = new (buf) X(4);
  static_assert(__is_same(decltype(p1), X *));
  int r1 = p1->v;
  auto *p2 = new (buf) X{15};
  int r2 = p2->v;
  auto *p3 = new (buf) X();
  int r3 = p3->v;
  auto *p4 = new (buf) X;
  int r4 = p4->v + 10;
  auto *p5 = new (buf) int(7);
  int r5 = *p5;
  auto *p6 = new (buf) int{8};
  int r6 = *p6;
  auto *p7 = new (buf) Agg{10, 20};
  int r7a = p7->a, r7b = p7->b;
  auto *p8 = new (buf) Agg(31, 32);
  int r8a = p8->a, r8b = p8->b;
  auto *p9 = new (buf) X[2]{X(31), X(32)};
  int r9a = p9[0].v, r9b = p9[1].v;
  auto *p10 = new (buf) X[]{X(40)};
  int r10 = p10[0].v;
  auto *p11 = new (buf) H2(60);
  static_assert(__is_same(decltype(p11), H2<int> *));
  int r11 = p11->v;
  auto *p12 = new (buf) auto(70);
  static_assert(__is_same(decltype(p12), int *));
  int r12 = *p12;
  printf("%d %d %d %d %d %d %d %d %d %d %d %d %d %d %d ", r1, r2, r3, r4, r5,
         r6, r7a, r7b, r8a, r8b, r9a, r9b, r10, r11, r12);
  return 0;
}

template <int N, class P> int test_valdep(P buf) {
  auto *p1 = new (buf) X(N);
  int r1 = p1->v;
  auto *p2 = new (H2)(N);
  int r2 = p2->v;
  delete p2;
  auto *p3 = new (H2){N + 9};
  int r3 = p3->v;
  delete p3;
  printf("%d %d %d ", r1, r2, r3);
  return 0;
}

template <class... As> int test_pack_placement(As... as) {
  auto *p = new (as...) X(89);
  return p->v;
}

template <class P> int test_throwing_placement(P tag) {
  try {
    (void)new (tag) Thrower(-1);
  } catch (int) {
  }
  return 0;
}

template <int N> constexpr int cx_new() {
  auto *p = new X(N);
  int r = p->v;
  delete p;
  return r;
}
static_assert(cx_new<5>() == 15);

alignas(X) unsigned char storage[sizeof(X) * 4];
alignas(Thrower) unsigned char throw_buf[sizeof(Thrower)];

int main() {
  test_placement(static_cast<void *>(storage));
  test_valdep<61>(static_cast<void *>(storage));
  int pack_v = test_pack_placement(static_cast<void *>(storage));
  int freed = 0;
  test_throwing_placement(Tag{throw_buf, &freed});
  printf("%d %d\n", pack_v, freed);
}
