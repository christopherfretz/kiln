// `requal_admissible` for the use of `f` without -DCERTIFIED, target `q`: Ok("q::"). With -DCERTIFIED the certified text is compiled: clang and kiln
// reject it (too few arguments), because the using-declaration of line 4 names the declaration without the default argument.
namespace p { struct T {}; constexpr int f(T, int) { return 1; } }
namespace q { using p::f; }
namespace p { constexpr int f(T, int = 5); }
#ifndef CERTIFIED
constexpr int s = f(p::T{});
#else
constexpr int s = q::f(p::T{});
#endif
int main() { return __builtin_printf("%d\n", s) < 0; }
