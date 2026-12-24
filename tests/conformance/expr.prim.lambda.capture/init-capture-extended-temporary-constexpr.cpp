// [expr.prim.lambda.capture]/6, [class.temporary]/6, [expr.const]: during
// constant evaluation too the temporary a reference init-capture binds
// lives as long as the closure object, and is destroyed after what was
// declared later. At namespace scope and in a static local it has static
// storage duration, so a constexpr or constinit closure can refer to it.
// All of these were rejected.
//@ expect: compile-ok
//@ std: c++20
//@ xfail(gcc): GCC 16.1 stops with an internal compiler error in `arm` and rejects the closures `h` and `r`
struct Q {
  int v;
  int *p;
  constexpr Q(int v, int *p = nullptr) : v(v), p(p) {}
  constexpr ~Q() {
    if (p) *p = *p * 10 + v;
    v = -1;
  }
};
constexpr Q mk(int i, int *p = nullptr) { return Q(i, p); }
struct Agg { const Q &r; };
struct Int { const int &r; };
struct N { int v; };

constexpr int order() {
  int o = 1;
  {
    Q a(2, &o);
    auto l = [&z = static_cast<const Q &>(mk(3, &o))] { return z.v; };
    Q b(4, &o);
    o = o * 10 + l();
  }
  return o;
}
static_assert(order() == 13432);
constexpr int bound() {
  int o = 1;
  {
    const auto &l = [&z = static_cast<const Q &>(mk(3, &o)),
                     &w = static_cast<const Q &>(mk(5, &o)), x = mk(6)] { return z.v + x.v; };
    Q b(4, &o);
    o = o * 10 + l();
  }
  return o;
}
static_assert(bound() == 19453);
constexpr int arm(bool t) {
  int o = 1;
  {
    auto l = [&z = t ? static_cast<const Q &>(mk(3, &o)) : static_cast<const Q &>(mk(5, &o))] {
      return z.v;
    };
    o = o * 10 + l();
  }
  return o;
}
static_assert(arm(true) == 133 && arm(false) == 155);
constexpr int copy() {
  int o = 1;
  {
    auto l = [z = Agg{mk(3, &o)}] { return z.r.v; };
    Q b(4, &o);
    o = o * 10 + l();
  }
  return o;
}
static_assert(copy() == 1343);
constexpr int loop() {
  int o = 1;
  for (int i = 3; i < 6; ++i) {
    auto l = [&z = static_cast<const Q &>(mk(i, &o))] { return z.v; };
    if (i == 4) continue;
    o = o * 10 + l();
  }
  return o;
}
static_assert(loop() == 133455);
template <class T> constexpr int inst(T i) {
  int o = 1;
  {
    auto l = [&z = static_cast<const Q &>(mk(i, &o))] { return z.v; };
    o = o * 10 + l();
  }
  return o;
}
static_assert(inst(3) == 133 && inst(4L) == 144);
// The closure is a temporary: the end of the full-expression.
constexpr int temporary() {
  int o = 1;
  [&z = static_cast<const Q &>(mk(3, &o))] { return z.v; }();
  return o * 10 + 5;
}
static_assert(temporary() == 135);

constexpr auto g = [&z = static_cast<const int &>(3)] { return z; };
static_assert(g() == 3);
constexpr auto h = [&z = static_cast<const N &>(N{4})] { return z.v; };
static_assert(h() == 4);
constexpr const auto &r = [&z = static_cast<const int &>(5)] { return z; };
static_assert(r() == 5);
constexpr auto c = [z = Int{6}] { return z.r; };
static_assert(c() == 6);
constinit auto i = [&z = static_cast<const int &>(7)] { return z; };
int f() {
  static constexpr auto l = [&z = static_cast<const int &>(8)] { return z; };
  static_assert(l() == 8);
  return l() + i();
}
