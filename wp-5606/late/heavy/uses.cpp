constexpr int f(int n){ int s=0; for(int i=0;i<n;++i) s+=i&3; return s; } int g(int n){ const int v=f(100000); return v+n; } int h(int n){ const int v=f(100000); return n?v:v+n; }
