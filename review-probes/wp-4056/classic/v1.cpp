#include "v.h"
extern template struct O<short>;
int main() { O<short>::I<int>::N one; return one.f() == 1 ? 0 : 1; }
