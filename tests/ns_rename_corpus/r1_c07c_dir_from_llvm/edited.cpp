// RENAME llvm -> mason
namespace other { constexpr int y = 10; }
constexpr int y = 1;
namespace mason { using namespace other; }
namespace mason { constexpr int ry = y; }
static_assert(mason::ry == 1);
