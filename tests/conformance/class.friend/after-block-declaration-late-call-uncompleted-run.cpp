// [temp.inst]/2: the other direction of after-block-declaration-late-call-run.cpp.
// Nothing completes `Holder<int>`, so its friend defines nothing here, and each
// call reaches the definition of the other translation unit. WP-6014.
//@ expect: run
//@ unit: Inputs/after-block-declaration-late-unit.cpp
//@ stdout: 7 7 7 7 7 7 7
#include <cstdio>
struct Token {};
#define LATE_FRIEND(...) \
  constexpr int size = sizeof(__VA_ARGS__); \
  template <class T> struct Holder { friend int ready(Token) { return 50; } }; \
  int accept(...); \
  namespace shop { int accept(const Holder<int> &); } \
  namespace depot { struct Item { int v; }; } \
  constexpr int pick = sizeof(accept(depot::Item{}));
// a generic lambda
namespace by_lambda {
inline auto run = [](auto) { int ready(Token); return ready(Token{}); };
LATE_FRIEND(run(1))
}
// a function template with a deduced return type
namespace by_deduced_template {
template <class U> auto run(U) { int ready(Token); return ready(Token{}); }
LATE_FRIEND(run(1))
}
// an abbreviated function template
namespace by_abbreviated_template {
auto run(auto) { int ready(Token); return ready(Token{}); }
LATE_FRIEND(run(1))
}
// a member function of a class template
namespace by_member {
template <class U> struct Runner { auto go(U) const { int ready(Token); return ready(Token{}); } };
LATE_FRIEND(Runner<int>{}.go(1))
}
// a member function of a local class in a function template
namespace by_local_class {
template <class U> auto run(U u) {
  struct Local { auto go(U) const { int ready(Token); return ready(Token{}); } };
  return Local{}.go(u);
}
LATE_FRIEND(run(1))
}
// a function
namespace by_function {
inline auto run(int) { int ready(Token); return ready(Token{}); }
LATE_FRIEND(run(1))
}
// a function template returning int
namespace by_int_template {
template <class U> int run(U) { int ready(Token); return ready(Token{}); }
LATE_FRIEND(run(1))
}
int main() {
  std::printf("%d %d %d %d %d %d %d\n", by_lambda::run(1), by_deduced_template::run(1),
              by_abbreviated_template::run(1), by_member::Runner<int>{}.go(1),
              by_local_class::run(1), by_function::run(1), by_int_template::run(1));
}
