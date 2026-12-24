#include "pre.h"
constexpr bool x = requires { requires (true || &typeid(f<int>()) != nullptr); };
