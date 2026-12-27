// The program of use-array-new-run.cpp and use-array-new-19-run.cpp. The
// initializers are written above line 1000 and used from line 1000 on; the
// use of Ctor's is its constructor.
#include <cstdio>
#include <source_location>
using SL = std::source_location;
constexpr int line(SL s = SL::current()) { return (int)s.line(); }
extern volatile int one;
volatile int one = 1;
struct Size { SL l = SL::current(); unsigned n = sizeof(SL::current()); };
struct Align { int l = line(); int n = __alignof__(line()); int p[3] = {1, 2, 3}; };
struct Class { int l = line(); int n = __builtin_isfpclass(1.0, line() < 1000 ? 0x3 : 0x3ff); int p[3] = {1, 2, 3}; };
struct Expect { int l = line(); int n = __builtin_expect_with_probability(1, 1, line() < 1000 ? 0.25 : 0.75) ? 5 : 6; int p[3] = {1, 2, 3}; };
char buffer[64];
struct Object { int l = line(); int n = __builtin_object_size(buffer + (line() < 1000 ? 0 : 8), sizeof(line()) == 4 ? 0 : 1); int p[3] = {1, 2, 3}; };
#line 100
struct Ctor { int l = line(); int n = sizeof(line()); int p[3] = {1, 2, 3}; constexpr Ctor() {} constexpr Ctor(int) {} };
template <class T> struct Template { T l = line(); T n = sizeof(SL::current()); int p[3] = {1, 2, 3}; };
constexpr int size(int n = sizeof(line())) { return n; }
struct Argument { int l = line(); int n = size(); int p[3] = {1, 2, 3}; };
static int values, wrong;
static int at(const SL &l) { return (int)l.line(); }
static int at(int l) { return l; }
static void check(const char *what, int got, int want) {
  ++values;
  if (got != want) { ++wrong; std::printf("%s: %d, expected %d\n", what, got, want); }
}
// `p` points to an array of at least two; its second element was
// initialized on line `l`.
template <class T> static void two(const char *what, T *p, int l, int n) {
  check(what, at(p[1].l), l);
  check(what, (int)p[1].n, n);
  delete[] p;
}
#line 988
template <class T> static T *in_template() { return new T[2]{T{}, T{}}; }
#define FORMS(T, l, n) \
  two(#T " [2]{}", new T[2]{T{}, T{}}, l, n); \
  two(#T " []{}", new T[]{T{}, T{}}, l, n); \
  two(#T " [3]()", new T[3](T{}, T{}), l, n); \
  two(#T " [2]{{}}", new T[2]{{}, {}}, l, n);
#line 1000
int main() {
  FORMS(Size, __LINE__, sizeof(SL))
  FORMS(Align, __LINE__, alignof(int))
  FORMS(Class, __LINE__, 1)
  FORMS(Expect, __LINE__, 5)
  FORMS(Object, __LINE__, 56)
  FORMS(Ctor, 100, sizeof(int))
  FORMS(Template<int>, __LINE__, sizeof(SL))
  FORMS(Argument, __LINE__, sizeof(int))
  two("template", in_template<Size>(), 988, sizeof(SL));
  two("template", in_template<Template<int>>(), 988, sizeof(SL));
  std::printf("%d values, %d wrong\n", values, wrong);
}
