namespace other { namespace sub { constexpr int v = 1; } }
namespace acme { namespace sub = other::sub; } namespace legacy { constexpr int m = 0; }
using namespace legacy::sub;
static_assert(v == 1);
