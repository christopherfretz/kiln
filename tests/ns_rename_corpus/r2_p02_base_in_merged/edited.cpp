// RENAME llvm -> mason
struct B { int m = 1; };
namespace mason { struct B { int m = 2; }; }
namespace mason { struct D : B { constexpr int f() const { return m; } }; }
static_assert(mason::D{}.f() == 1);
