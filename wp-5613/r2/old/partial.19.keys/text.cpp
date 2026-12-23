#include "hdr.h"
struct S2 {};
int main() { return use() + P<S>::v + P<S2>::v; }
