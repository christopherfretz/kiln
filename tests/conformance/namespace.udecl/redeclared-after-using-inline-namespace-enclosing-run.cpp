// The form of redeclared-after-using-inline-namespace-run.cpp with the
// using-declaration in the enclosing namespace of the inline one: the
// definition through the enclosing namespace defines the inline
// namespace's function ([namespace.def.general]/7). clang 22 and 19 agree;
// GCC 13, 14 and 16.1 reject the definition ("should have been declared
// inside 'q'") (WP-5941).
//@ expect: run
//@ skip(gcc): GCC rejects the definition beside the using-declaration
namespace q {
inline namespace v {
int one(int, int = 5);
int two(int, int = 5);
int two(long);
} // namespace v
using v::one;
using v::two;
} // namespace q
int q::one(int, int b) { return b; }
int q::two(int, int b) { return b; }
int q::two(long) { return 2; }
int main() { return q::one(0) == 5 && q::two(0) == 5 ? 0 : 1; }
