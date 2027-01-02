#include "wait.h"
void spin(unsigned long n) { old_ns::lib::Wait::idle(n); }
int main() { spin(1); }
