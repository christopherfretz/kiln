// Qualified lookup starts at the namespace named by the qualifier. Each
// overload has its own path, including the dependency overload that
// legacy::f(1) leaves unselected.
//@ written-refs: qualified-routes.refs
#include "Inputs/wp4142-dep.h"
#include "Inputs/wp4142-own.h"

int main() { return legacy::f(1); }
int wider() { return legacy::f(1L); }
int (*narrow_address)(int) = &legacy::f;
int (*wide_address)(long) = legacy::f;

namespace origin { constexpr int local = 99;
namespace detail {
struct Tag { static constexpr int member = 3; };
constexpr int get() { return Tag::member; }
}
}
namespace through { using namespace ::origin; }
namespace front {
using namespace ::through;
constexpr int local = 5;
}
namespace alias = front;
namespace nested_alias = alias::detail;

alias::detail::Tag tag;
static_assert(alias::detail::get() == 3);
static_assert(::front::detail::Tag::member == 3);
static_assert(nested_alias::get() + front::local == 8);

namespace imported { using x::f; }
int shadow_target() { return imported::f(0); }
