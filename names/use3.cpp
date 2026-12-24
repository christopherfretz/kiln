import P;
#define TY long
#define EXTRA 2
#include "h.inc"
int main() { return helper(0) * 10 + from_p(); }   // 102: two functions with internal linkage in two units
