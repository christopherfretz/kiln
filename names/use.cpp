#define NAME get_b
#define VALUE 2
#include "acc.inc"
import M;
int main() { return get_b() * 10 + from_m(); }   // 21
