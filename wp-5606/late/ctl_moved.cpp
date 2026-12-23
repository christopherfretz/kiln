constexpr int f(int); int g(){ const int v=f(0); return v; } constexpr int f(int){ return 30; }
