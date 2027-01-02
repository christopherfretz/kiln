template <class T> void idle(T n) { for (T i = 0; i < n; ++i) { 

    asm volatile("nop" : : "r"(n)); } }
void use() { idle<int>(1); idle<long>(2); }
