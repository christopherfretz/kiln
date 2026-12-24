// [expr.new]/9, [temp.inst]/4, [expr.const] (WP-6073): the constants of
// use-array-new-contexts-run.cpp with a default constructor that a use must
// first instantiate or define implicitly, and the initializer of an
// init-capture.
//@ expect: run
//@ std: c++20
//@ skip(clang): clang 19 and 22 crash on the uses with the larger bound
//@ stdout: instantiated 3 13
//@ stdout: defaulted 3 13
//@ stdout: argument 3 13
//@ stdout: template 13 13
//@ stdout: capture 5
//@ stdout: narrowed 13
constexpr int line(int l = __builtin_LINE()) { return l; }
extern "C" int printf(const char *, ...);
template <class T> constexpr int sum(T *p, int n) {
  int r = 0;
  for (int i = 0; i < n; ++i) r += p[i].v;
  delete[] p;
  return r;
}
template <class T> struct S {
  int v;
  constexpr S() : v(5) {}
  constexpr S(int x) : v(x) {}
};
struct D : S<double> { constexpr D(int x) : S(x) {} D() = default; };
#define BOUND line() < 2000 ? 2 : 4
struct Instantiated { int r = sum(new S<char>[BOUND]{1, 2}, BOUND); };
struct Defaulted { int r = sum(new D[BOUND]{1, 2}, BOUND); };
constexpr int argument(int r = sum(new S<long>[BOUND]{1, 2}, BOUND)) { return r; }
struct InTemplate { int r = sum(new S<short>[BOUND]{1, 2}, BOUND); };
struct InCondition { int r = sum(new S<bool>[BOUND]{1, 1}, BOUND); };
struct Used { S<int> *p = new S<int>[BOUND]{1, 2}; };
struct Capture { int r = [p = Used{}.p] { return p[3].v; }(); };
template <int N> struct Value { int v = N; };
constexpr int small[] = {Instantiated{}.r, Defaulted{}.r, argument()};
#line 2000
constexpr int large[] = {Instantiated{}.r, Defaulted{}.r, argument()};
template <class T> int value() { return Value<InTemplate{}.r>{}.v; }
template <class T> int condition() {
  if constexpr (InCondition{}.r == 12) return 13;
  return 0;
}
struct Used2 { int r = sum(new S<float>[BOUND]{1, 2}, BOUND); };
struct Narrowed { char r{Used2{}.r}; };
int main() {
  printf("instantiated %d %d\n", small[0], large[0]);
  printf("defaulted %d %d\n", small[1], large[1]);
  printf("argument %d %d\n", small[2], large[2]);
  printf("template %d %d\n", value<int>(), condition<int>());
  printf("capture %d\n", Capture{}.r);
  printf("narrowed %d\n", Narrowed{}.r);
}
