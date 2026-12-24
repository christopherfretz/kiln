// [temp.inst]/2: the other direction of after-block-declaration-late-run.cpp.
// `depot::Item` does not find `shop::accept`, so nothing completes
// `Holder<int>`, its friend is never instantiated, and the function the block
// declares has no definition: `__builtin_constant_p` is 0 in every body.
// clang 19 and 22 and g++ 13, 14 and 16.1 agree. WP-6014.
//@ expect: run
//@ strict-diags
//@ diag: 34 warning "is not defined"
//@ diag: 34 note "used here"
//@ diag: 39 warning "is not defined"
//@ diag: 39 note "used here"
//@ diag: 44 warning "is not defined"
//@ diag: 44 note "used here"
//@ diag: 49 warning "is not defined"
//@ diag: 49 note "used here"
//@ diag: 55 warning "is not defined"
//@ diag: 55 note "used here"
//@ diag: 62 warning "is not defined"
//@ diag: 62 note "used here"
//@ diag: 67 warning "is not defined"
//@ diag: 67 note "used here"
//@ stdout: 7 7 7 7 7 7 7
#include <cstdio>
struct Token {};
#define LATE_FRIEND(...) \
  constexpr int size = sizeof(__VA_ARGS__); \
  template <class T> struct Holder { friend constexpr int ready(Token) { return 1; } }; \
  int accept(...); \
  namespace shop { int accept(const Holder<int> &); } \
  namespace depot { struct Item { int v; }; } \
  constexpr int pick = sizeof(accept(depot::Item{}));
// a generic lambda
namespace by_lambda {
inline constexpr auto run = [](auto) { constexpr int ready(Token); return __builtin_constant_p(ready(Token{})) ? 50 : 7; };
LATE_FRIEND(run(1))
}
// a function template with a deduced return type
namespace by_deduced_template {
template <class U> constexpr auto run(U) { constexpr int ready(Token); return __builtin_constant_p(ready(Token{})) ? 50 : 7; }
LATE_FRIEND(run(1))
}
// an abbreviated function template
namespace by_abbreviated_template {
constexpr auto run(auto) { constexpr int ready(Token); return __builtin_constant_p(ready(Token{})) ? 50 : 7; }
LATE_FRIEND(run(1))
}
// a member function of a class template
namespace by_member {
template <class U> struct Runner { constexpr auto go(U) const { constexpr int ready(Token); return __builtin_constant_p(ready(Token{})) ? 50 : 7; } };
LATE_FRIEND(Runner<int>{}.go(1))
}
// a member function of a local class in a function template
namespace by_local_class {
template <class U> constexpr auto run(U u) {
  struct Local { constexpr auto go(U) const { constexpr int ready(Token); return __builtin_constant_p(ready(Token{})) ? 50 : 7; } };
  return Local{}.go(u);
}
LATE_FRIEND(run(1))
}
// a function
namespace by_function {
inline constexpr auto run(int) { constexpr int ready(Token); return __builtin_constant_p(ready(Token{})) ? 50 : 7; }
LATE_FRIEND(run(1))
}
// a function template returning int
namespace by_int_template {
template <class U> constexpr int run(U) { constexpr int ready(Token); return __builtin_constant_p(ready(Token{})) ? 50 : 7; }
LATE_FRIEND(run(1))
}
int main() {
  std::printf("%d %d %d %d %d %d %d\n", by_lambda::run(1), by_deduced_template::run(1),
              by_abbreviated_template::run(1), by_member::Runner<int>{}.go(1),
              by_local_class::run(1), by_function::run(1), by_int_template::run(1));
}
