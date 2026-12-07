// RENAME llvm -> mason
struct B { };
namespace mason { struct B { using T = char; }; }
namespace mason { template<class T> struct X : B { constexpr int f() { return sizeof(T); } }; }
static_assert(mason::X<int>{}.f() == 4);
