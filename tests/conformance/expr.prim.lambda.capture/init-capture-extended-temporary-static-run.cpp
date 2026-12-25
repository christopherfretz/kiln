// [expr.prim.lambda.capture]/6, [class.temporary]/6, [basic.start.term],
// [stmt.dcl]/3: the temporary a reference init-capture binds has the
// storage duration of the variable that holds the closure: static at
// namespace scope and in a static local (constructed once, also when the
// function is entered again or a first initialization threw), thread for a
// `thread_local`. It is destroyed at exit. At namespace scope the lambda
// read a dead stack slot. The object of the initialization that threw is
// destroyed at exit as well, in the storage the second one reuses
// (`twice`; clang and GCC).
//@ expect: run
//@ std: c++20
extern "C" int printf(const char *, ...);
int made, gone, twice;
struct Last {
  ~Last() { printf("%s\n", made == gone && twice == 1 ? "end" : "COUNT"); }
} last;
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
int count, tries;
int th() { if (tries++ == 0) throw 1; return 1; }
Y first(1);
auto g = [&z = static_cast<const Y &>(mk(2))] { return z.v; };
static const auto &r = [&z = static_cast<const Y &>(mk(3))] { return z.v; };
struct Agg { const Y &r; };
auto c = [z = Agg{mk(4)}] { return z.r.v; };
auto s = [&z = static_cast<const int &>(6)] { return z; };
using A2 = Y[2];
auto arr = [&z = static_cast<const A2 &>(A2{Y(7), Y(8)})] { return z[1].v; };
Y second(9);
void local() {
  static auto l = [&z = static_cast<const Y &>(mk(11))] { return ++count + z.v; };
  printf("%d ", l());
}
void retried() {
  static auto l = [&z = static_cast<const Y &>(mk(12)), n = th()] { return z.v + n; };
  printf("%d ", l());
}
void per_thread() {
  thread_local auto l = [&z = static_cast<const Y &>(mk(13))] { return z.v; };
  printf("%d ", l());
}
int main() {
  printf("%d %d %d %d %d ", g(), r(), c(), s(), arr());
  local();
  local();
  for (int i = 0; i < 3; ++i) {
    try {
      retried();
    } catch (int) {
      printf("caught ");
    }
  }
  per_thread();
  per_thread();
  printf("main ");
}
