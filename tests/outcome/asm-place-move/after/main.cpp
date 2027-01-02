#include "wait.h"
void spin(unsigned long n) { new_namespace::lib::Wait::idle(n); }
int main() { spin(1); }
