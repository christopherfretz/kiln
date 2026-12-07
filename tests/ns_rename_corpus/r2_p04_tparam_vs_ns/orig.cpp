// RENAME llvm -> mason
namespace yaml { constexpr int v = 1; }
namespace mason { namespace yaml { constexpr int v = 2; } }
struct Y { static constexpr int v = 3; };
namespace llvm { template<class T> constexpr int f() { return yaml::v; } template<class yaml> constexpr int g() { return yaml::v; } }
static_assert(llvm::f<int>() == 1 && llvm::g<Y>() == 3);
