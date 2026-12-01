namespace other { namespace sub { constexpr int v = 1; } }
namespace legacy { namespace sub = other::sub; constexpr int m = 0; }
using namespace legacy::sub;
static_assert(v == 1);
