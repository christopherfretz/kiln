// [expr.prim.lambda.closure]/13, p13-capture-copy-assignment.cpp: a library
// that asks whether a closure can be assigned, and else destroys and
// constructs it, takes the second way for one that captures a class with a
// non-trivial copy assignment operator (WP-5832).
//@ std: c++20
//@ expect: run
//@ stdout: destroy and construct
//@ stdout: destroy and construct
//@ stdout: assign
//@ stdout: 2 2
#include <memory>
#include <new>
#include <type_traits>
extern "C" int printf(const char *, ...);
template <class T> void set(T &a, const T &b) {
  if constexpr (std::is_nothrow_copy_assignable_v<T>) {
    a = b;
    printf("assign\n");
  } else {
    a.~T();
    ::new (&a) T(b);
    printf("destroy and construct\n");
  }
}
int main() {
  auto make = [](int i) { return [p = std::make_shared<int>(i)] { return *p; }; };
  auto l = make(1), m = make(2);
  set(l, m);
  auto make_default = [](std::shared_ptr<int> p) { return [=]() mutable { return *p; }; };
  auto d = make_default(std::make_shared<int>(1)), e = make_default(std::make_shared<int>(2));
  set(d, e);
  auto none = [] {};
  set(none, none);
  printf("%d %d\n", l(), d());
}
