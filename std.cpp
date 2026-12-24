#include <type_traits>
struct S {};
template <> struct std::is_same<S, int> : std::true_type {};
