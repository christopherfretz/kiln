namespace n { int f(int); }
namespace p { using n::f __attribute__((deprecated)); }
namespace q { using n::f; }
int r1 = p::f(0);
int r2 = q::f(0);
