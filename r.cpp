struct Y { static constexpr bool v = true; };
#define NAME q1
#define LHS requires { requires
#define RHS ; }
#include "r.h"
#undef NAME
#undef LHS
#undef RHS
#define NAME q2
#define LHS (
#define RHS )
#include "r.h"
bool a = q1<Y>, b = q2<Y>;
