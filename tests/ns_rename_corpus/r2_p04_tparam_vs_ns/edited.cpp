// RENAME llvm -> mason
namespace yaml { constexpr int v = 1; }
namespace mason { namespace yaml { constexpr int v = 2; } }
struct Y { static constexpr int v = 3; };
namespace mason { template<class T> constexpr int f() { return yaml::v; } template<class yaml> constexpr int g() { return yaml::v; } }
static_assert(mason::f<int>() == 1 && mason::g<Y>() == 3);
