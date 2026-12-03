// Both forms of namespace splice start qualified lookup in the namespace
// denoted by reflection. A class splice still uses member lookup.
//@ written-refs: qualified-route-splice.refs
//@ std: c++26
//@ args: -freflection
//@ skip(clang): clang does not implement P2996 reflection
namespace d {
constexpr int f(int n) { return n; }
constexpr long f(long n) { return n; }
}
namespace legacy { using namespace ::d; }

constexpr auto r = ^^legacy;
static_assert([:^^legacy:]::f(2) == 2);
static_assert([:r:]::f(2L) == 2);
struct Class { static constexpr int v = 3; };
static_assert([:^^Class:]::v == 3);
