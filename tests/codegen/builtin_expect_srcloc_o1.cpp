//@ args: -O1
// `__builtin_expect_with_probability` in a default member initializer or
// default argument, with a probability that holds a source location
// (spec/ast.md §5.8 "Position", WP-5556): the operand of
// `llvm.expect.with.probability` is folded for the use on line 100 (0.75),
// not where the initializer is written (0.25).
#define ON __attribute__((optnone))
extern volatile int rt;
constexpr int line(int l = __builtin_LINE()) { return l; }
struct A { long a = __builtin_expect_with_probability(rt, 1, line() < 50 ? 0.25 : 0.75) ? 1 : 2; };
long arg(long a = __builtin_expect_with_probability(rt, 1, line() < 50 ? 0.25 : 0.75));
#line 100
ON long member() { return A{}.a; }
ON long argument() { return arg(); }
