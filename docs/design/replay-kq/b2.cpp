namespace other { struct Q {}; constexpr int operator+(Q, long) { return 1; } }
constexpr int operator+(other::Q, int) { return 2; }
namespace legacy { constexpr int operator+(other::Q, const char*) { return 0; } }
namespace legacy { constexpr int k() { return other::Q{} + 1; } }
static_assert(legacy::k() == 1);
