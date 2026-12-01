namespace acme { namespace x { constexpr int y = 1; } }
namespace A = ::acme::x;
namespace legacy { namespace x { constexpr int z = 2; } }
static_assert(A::y == 1);
