// [expr.prim.lambda.capture]/6, [class.temporary]/6, [stmt.jump]/2,
// [except.ctor]: the temporary a reference init-capture binds is destroyed
// exactly once when its scope is left by `break`, `continue`, `goto`,
// `return` or an exception, and when a later capture's initializer throws.
//@ expect: run
//@ std: c++20
extern "C" int printf(const char *, ...);
// Counts constructions and destructions: every object is destroyed
// exactly once.
int made, gone, twice;
struct Y {
  int v;
  Y *self;
  Y(int v) : v(v), self(this) { ++made; }
  Y(const Y &o) : v(o.v), self(this) { ++made; }
  ~Y() {
    if (self != this) ++twice;
    self = nullptr;
    ++gone;
    printf("~%d ", v);
  }
};
Y mk(int i) { return Y(i); }
void check() { printf("%s|\n", made == gone && twice == 0 ? "" : "COUNT "); }
int th(int i) { if (i) throw i; return 0; }
#define T(...) { try { Y a(10); __VA_ARGS__ } catch (int) { printf("caught "); } check(); }
#define L(i) [&z = static_cast<const Y &>(mk(i))] { printf("use%d ", z.v); }
int ret(int q) {
  auto l = L(q);
  if (q == 1) return 1;
  l();
  return 2;
}
int main() {
  T(for (int i = 1; i < 6; ++i) { auto l = L(i); if (i == 2) continue; if (i == 4) break; l(); })
  T(for (auto l = L(1); a.v; ) { l(); break; } printf("x ");)
  T(int i = 1; again: { auto l = L(i); l(); if (i++ < 3) goto again; } printf("x ");)
  T({ auto l = L(1); l(); goto out; } printf("not here "); out: printf("out ");)
  T(switch (a.v) { case 10: { auto l = L(1); l(); break; } default:; } printf("x ");)
  T(ret(1);)
  T(ret(2);)
  T(auto l = L(1); l(); th(1); printf("not here ");)
  T(auto l = [&z = static_cast<const Y &>(mk(1)), n = th(1)] {}; l();)
  T(auto l = [&z = static_cast<const Y &>(mk(1)), n = th(0)] { printf("use%d ", z.v); }; l();)
  T(auto l = [&z = static_cast<const Y &>(mk(1)), &w = static_cast<const Y &>(mk(2)),
              x = mk(3), n = th(1)] {}; l();)
  T(auto l = [&z = a.v ? static_cast<const Y &>(mk(1)) : static_cast<const Y &>(mk(2)),
              n = th(1)] {}; l();)
}
