// [expr.prim.req.nested]/1, [temp.constr.op]/2, /3: concepts and a function
// template read from a precompiled header skip the same operands (WP-5771).
//@ expect: run
//@ std: c++20
//@ pch: Inputs/skipped_operand.h
//@ stdout: 7 7
constexpr bool c = C<X>;
static_assert(!c && D<X>);
int main() { printf("%d %d\n", Has<X> ? 50 : 7, f<X>()); }
