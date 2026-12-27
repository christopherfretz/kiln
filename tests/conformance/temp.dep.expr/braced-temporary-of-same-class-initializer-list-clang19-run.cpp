// CWG1467 as clang 19 applies it: `Y{y}` copies `y` although `Y` has a
// constructor taking `std::initializer_list<Y>` (clang 20 and later choose
// that one, CWG2137). In a template the copy is a prvalue of `Y` too, so a
// call deduces from it, and the instantiation makes it once (WP-5987).
//@ expect: run
//@ strict-diags
//@ requires: clang<22
//@ stdout: 1 copies 1
//@ stdout: 1 copies 1
//@ stdout: 1 moves 1
#include <initializer_list>
extern "C" int printf(const char*, ...);
int copies, moves, lists;
struct Y {
  Y() {}
  Y(const Y&) { ++copies; }
  Y(Y&&) { ++moves; }
  Y(std::initializer_list<Y>) { ++lists; }
};
struct Z { Y y; };
template <class T, class D> T f(const D&) { return 1; }
template <class T> T f(Z) { return 2; }
template <class T> struct Id { using type = Y; };
template <class T> void g(T) {
  Y y;
  int r = f<T>(Y{y});
  printf("%d copies %d\n", r, copies + 10 * moves + 100 * lists);
  copies = 0;
  typename Id<T>::type z = Y{y};
  r = f<T>(z);
  printf("%d copies %d\n", r, copies + 10 * moves + 100 * lists);
  copies = 0;
  r = f<T>(Y{static_cast<Y&&>(y)});
  printf("%d moves %d\n", r, moves + 10 * copies + 100 * lists);
}
int main() { g(0); }
