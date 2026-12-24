#include "f5.h"
int other();
int main() { int a = cl<int>{}.m(); int b = other(); printf("%d %d\n", a, b); }
