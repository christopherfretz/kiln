#include <cstdio>
void f();
void blk() { __attribute__((constructor)) void f(); }
void f() { std::puts("f runs before main"); }
int main() { std::puts("main"); }
