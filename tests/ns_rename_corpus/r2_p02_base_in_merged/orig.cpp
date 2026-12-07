// RENAME llvm -> mason
struct B { int m = 1; };
namespace mason { struct B { int m = 2; }; }
namespace llvm { struct D : B { constexpr int f() const { return m; } }; }
static_assert(llvm::D{}.f() == 1);
