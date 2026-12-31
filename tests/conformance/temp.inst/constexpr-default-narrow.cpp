// [dcl.init.list]/7: checking a narrowing conversion can need a body
// while the default is still being formed. No call uses the argument.
//@ expect: compile-fail
//@ std: c++20
//@ diag: 9:24 error "constant expression evaluates to 1000 which cannot be narrowed to type 'char'"
struct P;
template<int I, class T> constexpr int value() { return I; }
void good(char c = char{value<4, P>()});
void bad(char c = char{value<1000, P>()});
