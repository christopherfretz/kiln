// `constructor` on a member function's definition in a precompiled header,
// instantiated and explicitly specialized in the consumer (WP-4505).
//@ expect: run
//@ pch: Inputs/member-definition.h
//@ stdout: b1 spec f1 f4 main
void (*volatile p)() = &K<int>::f;
template <> void K<short>::f() { printf("spec "); }
template struct K<char>;
int main() { printf("main\n"); }
