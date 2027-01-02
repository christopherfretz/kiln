namespace new_namespace::lib { struct Wait { static void idle(unsigned long n); }; inline void Wait::idle(unsigned long n) { for (unsigned long i = 0; i < n; ++i) { __asm__ __volatile__("nop"); } } }
