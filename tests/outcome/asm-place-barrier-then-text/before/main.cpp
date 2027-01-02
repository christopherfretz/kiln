#include "barrier.h"
namespace old_ns::lib { struct Wait { static void idle(unsigned long n); }; inline void Wait::idle(unsigned long n) { for (unsigned long i = 0; i < n; ++i) { BARRIER(); __asm__ __volatile__("nop"); } } }
void spin(unsigned long n) { old_ns::lib::Wait::idle(n); }
int main() { spin(1); }
