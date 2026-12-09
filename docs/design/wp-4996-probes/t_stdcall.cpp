#include <type_traits>
#include <functional>
static_assert(std::__call_is_nothrow_<const std::hash<int>&, const int&>::value);
static_assert(std::is_nothrow_invocable<const std::hash<int>&, const int&>::value);
