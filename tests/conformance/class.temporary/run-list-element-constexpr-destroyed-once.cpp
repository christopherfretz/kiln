// The prvalue element of a braced list is the parameter's object: constant
// evaluation and the emitted code count one construction (+1) and one
// destruction (+10) ([dcl.init.general]/16.6.1, WP-6319).
//@ expect: run
//@ std: c++20
//@ stdout: 11001 11001 11001 11
extern "C" int printf(const char *, ...);
struct C {
  int *count;
  constexpr C(int *p) : count(p) { ++*p; }
  constexpr C(const C &o) : count(o.count) { *count += 100; }
  constexpr ~C() { *count += 10; }
};
constexpr int take(C c) { return *c.count; }
constexpr int argument() {
  int n = 0;
  int r = take({C(&n)});
  return n * 1000 + r;
}
constexpr int conditional(bool b) {
  int n = 0;
  int r = take({b ? C{C{&n}} : C(&n)});
  return n * 1000 + r;
}
constexpr int temporary() {
  int n = 0;
  C{(void(), C{&n})};
  return n;
}
static_assert(argument() == 11001);
static_assert(conditional(true) == 11001);
static_assert(conditional(false) == 11001);
static_assert(temporary() == 11);
int main() {
  bool b = true;
  printf("%d %d %d %d\n", argument(), conditional(b), conditional(!b), temporary());
}
