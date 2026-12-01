namespace acme { inline namespace v { constexpr int a = 1; } }
namespace legacy { namespace v { constexpr int b = 2; } }
static_assert(legacy::b == 2);
