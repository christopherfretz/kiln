#include "pre.h"
template<class T> constexpr bool x = requires { requires (true || &typeid(f<int>()) != nullptr); }; static_assert(x<int>);
