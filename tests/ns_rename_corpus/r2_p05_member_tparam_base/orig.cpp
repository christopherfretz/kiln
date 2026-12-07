// RENAME llvm -> mason
struct B { };
namespace mason { struct B { using T = char; }; }
namespace llvm { template<class T> struct X : B { constexpr int f() { return sizeof(T); } }; }
static_assert(llvm::X<int>{}.f() == 4);
