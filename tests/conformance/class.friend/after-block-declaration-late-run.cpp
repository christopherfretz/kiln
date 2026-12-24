// [basic.link]/8, [class.friend]/4, [temp.inst]/3: the friend definition that
// `Holder<int>` instantiates redeclares the function an earlier function body
// declared at block scope, also when that body was instantiated for its deduced
// return type before the class was complete. Overload resolution completes the
// class here: it asks whether `shop::Item` converts to `Holder<int>`.
//
// The standard says that the two declarations are one function; it does not say
// what `__builtin_constant_p` answers for a call whose definition comes later
// (GCC's manual: 0 means only that the compiler cannot prove a constant). kiln
// follows clang 19 and 22, which fold the builtin with the definition the
// function has at the end of the translation unit: 50 at every optimization
// level. g++ 13, 14 and 16.1 answer 7 at -O0, and 7 or 50 with optimization, by
// version and by what is inlined. The same declarations without the builtin,
// on which every compiler agrees: after-block-declaration-late-call-run.cpp.
// Reduced from real code. WP-6014.
//@ expect: run
//@ strict-diags
//@ stdout: 50 50 50 50 50 50
#include <cstdio>
struct Token {};
#define LATE_FRIEND(...) \
  constexpr int size = sizeof(__VA_ARGS__); \
  template <class T> struct Holder { friend constexpr int ready(Token) { return 1; } }; \
  int accept(...); \
  namespace shop { int accept(const Holder<int> &); } \
  namespace shop { struct Item { int v; }; } \
  constexpr int pick = sizeof(accept(shop::Item{}));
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
int main() {
  std::printf("%d %d %d %d %d %d\n", by_lambda::run(1), by_deduced_template::run(1),
              by_abbreviated_template::run(1), by_member::Runner<int>{}.go(1),
              by_local_class::run(1), by_function::run(1));
}
