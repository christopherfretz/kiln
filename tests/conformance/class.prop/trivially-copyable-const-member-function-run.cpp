// [class.prop]/1, [func.wrap.func]: libstdc++'s std::function stores a
// callable in place if it is trivially copyable and small, else on the heap.
// Object files of different compilers share function objects, so kiln answers
// as clang and g++ and puts these on the heap: a class with a `const std::pair`
// member, a class whose user-deleted assignment operator would be non-trivial,
// a closure that captures a const object of such a class. `Plain` is in place
// by the wording and in g++; clang alone puts it on the heap (WP-6272).
//@ std: c++20
//@ expect: run
//@ stdout: 1 2 3 4 5
//@ stdout: heap 1 1 1 in place 1 1
#include <functional>
#include <utility>
extern "C" int printf(const char *, ...);
struct Assign {
  int i;
  Assign(int i) : i(i) {}
  Assign(const Assign &) = default;
  Assign &operator=(const Assign &o) { i = o.i; return *this; }
};
struct Pair { const std::pair<int, int> p; int operator()() const { return p.first; } };
struct Deleted {
  Assign a;
  Deleted(int i) : a(i) {}
  Deleted(const Deleted &) = default;
  Deleted &operator=(const Deleted &) = delete;
  int operator()() const { return a.i; }
};
struct I { int i; };
struct Plain { const I e; int operator()() const { return e.i; } };
struct Scalar { const int i; int operator()() const { return i; } };
template <class F> bool in_place(const std::function<int()> &f) {
  const char *t = reinterpret_cast<const char *>(f.template target<F>());
  const char *b = reinterpret_cast<const char *>(&f);
  return t >= b && t < b + sizeof(f);
}
int main() {
  const Assign a(3);
  auto l = [a] { return a.i; };
  std::function<int()> f1 = Pair{{1, 0}}, f2 = Deleted(2), f3 = l, f4 = Plain{{4}}, f5 = Scalar{5};
  std::function<int()> c1 = f1, c2 = f2, c3 = f3, c4 = f4, c5 = f5;
  f1 = f2, f2 = f3, f3 = f4, f4 = f5, f5 = nullptr;
  printf("%d %d %d %d %d\n", c1(), c2(), c3(), c4(), c5());
#if defined(__clang__) && !defined(__KILN__)
  constexpr bool plain = false;
#else
  constexpr bool plain = true;
#endif
#if defined(__GLIBCXX__)
  printf("heap %d %d %d in place %d %d\n", !in_place<Pair>(c1), !in_place<Deleted>(c2), !in_place<decltype(l)>(c3), in_place<Plain>(c4) == plain, in_place<Scalar>(c5));
#else
  printf("heap 1 1 1 in place 1 1\n");
#endif
}
