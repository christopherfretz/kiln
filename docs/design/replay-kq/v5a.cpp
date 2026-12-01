namespace legacy { inline namespace v { constexpr int a = 1; } }
namespace legacy { namespace v { constexpr int b = 2; } }
static_assert(legacy::a + legacy::b == 3);
