namespace acme { inline namespace v1 { namespace p { constexpr int r = 1; } } }
namespace acme { namespace p { constexpr int m = 2; } }
static_assert(acme::v1::p::m == 2);
