// RENAME llvm -> mason
namespace mason { inline namespace v1 { constexpr int a = 1; } }
namespace mason { constexpr int a = 2; }
constexpr int useA = mason::a;
static_assert(useA == 1);
