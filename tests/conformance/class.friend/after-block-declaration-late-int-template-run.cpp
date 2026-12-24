// The control of after-block-declaration-late-run.cpp: the return type is
// written, so nothing needs the body before main's call. It is instantiated
// after `Holder<int>` ([temp.inst]/5, [temp.point]/1), and its block-scope
// declaration redeclares the friend instead of the reverse. This row was right
// before WP-5751 as well. WP-6014.
//@ expect: run
//@ stdout: 50
#include <cstdio>
struct Token {};
#define LATE_FRIEND(...) \
  constexpr int size = sizeof(__VA_ARGS__); \
  template <class T> struct Holder { friend constexpr int ready(Token) { return 1; } }; \
  int accept(...); \
  namespace shop { int accept(const Holder<int> &); } \
  namespace shop { struct Item { int v; }; } \
  constexpr int pick = sizeof(accept(shop::Item{}));
// a function template returning int
namespace by_int_template {
template <class U> constexpr int run(U) { constexpr int ready(Token); return __builtin_constant_p(ready(Token{})) ? 50 : 7; }
LATE_FRIEND(run(1))
}
int main() {
  std::printf("%d\n", by_int_template::run(1));
}
