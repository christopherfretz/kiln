namespace sub { constexpr int v = 1; }
namespace legacy { namespace sub { constexpr int v = 2; } }
namespace acme { namespace user { using namespace sub; constexpr int r = v; } }
static_assert(acme::user::r == 1);
