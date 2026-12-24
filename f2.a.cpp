#include "f2.h"
int other();
int main() { int a = f<[](int) { return 5; }>(); int b = other(); printf("%d %d\n", a, b); }
