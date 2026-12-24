#include "f6.h"
int other();
int main() { int a = use<int>(); int b = other(); printf("%d %d\n", a, b); }
