// RENAME llvm -> mason
struct B { static void* operator new(decltype(sizeof 0) n); int m = 1; };
namespace mason { struct B { static void* operator new(decltype(sizeof 0) n) = delete; int m = 2; }; }
namespace mason { struct D : B {}; inline D* make() { return new D; } constexpr int val() { return D{}.m; } }
static_assert(mason::val() == 1);
