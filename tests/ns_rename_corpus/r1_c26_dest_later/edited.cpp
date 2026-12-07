// RENAME llvm -> mason
constexpr int qq = 1;
namespace mason {}
namespace mason { constexpr int qq = 2; }
namespace mason { constexpr int rq = qq; }
static_assert(mason::rq == 1);
