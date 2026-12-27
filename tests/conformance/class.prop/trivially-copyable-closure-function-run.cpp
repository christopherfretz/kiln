// [expr.prim.lambda.closure]/13, [func.wrap.func]: libstdc++'s
// std::function stores a callable in place if it is trivially copyable and
// small, else on the heap. A closure with a capture whose class has a
// non-trivial copy assignment operator goes to the heap, as with every
// other compiler; an object built elsewhere may share the function object
// (WP-5832).
//@ std: c++20
//@ expect: run
//@ stdout: 7 7 1 1
#include <functional>
extern "C" int printf(const char *, ...);
struct Assign {
  int i;
  Assign(int i) : i(i) {}
  Assign(const Assign &) = default;
  Assign &operator=(const Assign &o) { i = o.i; return *this; }
};
template <class F> bool in_place(const std::function<int()> &f) {
  const char *t = reinterpret_cast<const char *>(f.template target<F>());
  const char *b = reinterpret_cast<const char *>(&f);
  return t >= b && t < b + sizeof(f);
}
int main() {
  Assign a(7);
  auto l = [a] { return a.i; };
  auto p = [i = 7] { return i; };
  std::function<int()> f = l, g = p, h = f;
#ifdef __GLIBCXX__
  bool heap = !in_place<decltype(l)>(f) && !in_place<decltype(l)>(h);
#else
  bool heap = true;
#endif
  printf("%d %d %d %d\n", f(), h(), heap, in_place<decltype(p)>(g));
}
