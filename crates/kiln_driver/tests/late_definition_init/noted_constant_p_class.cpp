// An operand of class type is no constant: 0 where the operand has a side effect, else the fold fails.
struct S { int i; };
S make();
S object;
int call = __builtin_constant_p(make()) ? 1 : 2;
int name = __builtin_constant_p(object) ? 1 : 2;
int noted_call = (1.0 / 0.0 > 0) + (__builtin_constant_p(make()) ? 1 : 2);
int noted_name = (1.0 / 0.0 > 0) + (__builtin_constant_p(object) ? 1 : 2);
S make() { return {}; }
int main() { return call * 27 + name * 9 + noted_call * 3 + noted_name; }
