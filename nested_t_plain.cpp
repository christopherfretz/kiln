#include "pre.h"
template<class T> constexpr bool x = requires { requires (true || bad<int>()); }; static_assert(x<int>);
