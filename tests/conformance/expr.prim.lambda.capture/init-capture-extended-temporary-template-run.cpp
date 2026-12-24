// [expr.prim.lambda.capture]/6, /17, [class.temporary]/6: the temporaries
// that the reference init-captures of a lambda in a template bind,
// type-dependent or not, and those of an init-capture pack: each
// instantiation extends its own.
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
struct D : Y { D(int v) : Y(v) {} };
struct Agg { const Y &r; };
template <class T> void dep(T i) {
  Y a(10);
  auto l = [&z = static_cast<const Y &>(mk(i))] { printf("use%d ", z.v); };
  Y b(20);
  l();
}
template <class T> void deptype() {
  Y a(10);
  auto l = [&z = static_cast<const T &>(T(3))] { printf("use%d ", z.v); };
  Y b(20);
  l();
}
template <class T> void nondep() {
  Y a(10);
  auto l = [&z = static_cast<const Y &>(mk(4))] { printf("use%d ", z.v); };
  Y b(20);
  l();
}
template <class T> void stat() {
  static auto l = [&z = static_cast<const int &>(sizeof(T))] { return z; };
  printf("%d ", l());
}
template <class... T> void pack(T... i) {
  Y a(10);
  auto l = [&...z = static_cast<const Y &>(mk(i))] { (printf("use%d ", z.v), ...); };
  Y b(20);
  l();
}
template <class... T> void pack_copy(T... i) {
  Y a(10);
  auto l = [... z = Agg{mk(i)}] { (printf("use%d ", z.r.v), ...); };
  Y b(20);
  l();
}
int main() {
  dep(1), check();
  dep(2L), check();
  deptype<Y>(), check();
  deptype<D>(), check();
  nondep<int>(), check();
  nondep<long>(), check();
  stat<char>(), stat<short>(), stat<char>(), check();
  pack(5, 6), check();
  pack(), check();
  pack_copy(7, 8L), check();
  auto g = [](auto i) {
    Y a(10);
    auto l = [&z = static_cast<const Y &>(mk(i))] { printf("use%d ", z.v); };
    Y b(20);
    l();
  };
  g(9), check();
  g(11L), check();
}
