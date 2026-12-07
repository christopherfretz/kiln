// RENAME llvm -> mason
namespace other { constexpr int z = 10; }
constexpr int z = 1;
namespace mason { using namespace other; }
namespace mason { constexpr int useZ = z; }
static_assert(mason::useZ == 1);
