#include "hdr.h"
struct S2 {};
int main() { return use() + f(S{}) + g(S{}) + f(S2{}) + g(S2{}); }
