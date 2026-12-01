namespace legacy { constexpr int f(int) { return 1; } }
namespace legacy { constexpr int f(long) { return 2; } }
namespace user { using legacy::f; constexpr int r = f(1L); }
static_assert(user::r == 2);
