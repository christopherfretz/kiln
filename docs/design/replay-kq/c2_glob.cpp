namespace other { constexpr int h(int) { return 2; } }
namespace acme { using namespace other; }
constexpr int h(long) { return 1; }
namespace acme { constexpr int k() { return ::h(1); } }
static_assert(acme::k() == 1);
