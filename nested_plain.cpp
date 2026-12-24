#include "pre.h"
constexpr bool x = requires { requires (true || bad<int>()); };
