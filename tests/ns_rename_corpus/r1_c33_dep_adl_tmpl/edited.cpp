// RENAME llvm -> mason
namespace mason { struct S {}; }
namespace mason { constexpr int k(mason::S&) { return 2; } }
constexpr int k(const mason::S&) { return 1; }
template<class T> constexpr int call(T t) { return k(t); }
static_assert(call(mason::S{}) == 1);
