struct Pointer { const int* p = (const int[]){3, 2}; };
int use() { static constexpr Pointer s{}; return *s.p; }
