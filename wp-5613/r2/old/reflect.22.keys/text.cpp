#include "hdr.h"
struct S2 { int size; };
int main() { return use() + P<S>::v + P<S2>::v + whole<S>() + g<S>(); }
