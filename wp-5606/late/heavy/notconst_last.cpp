constexpr int f(int n){ int s=0; for(int i=0;i<n;++i) s+=i&3; return s; } int g(int n){ const int v=f(100000)+n; return v+1; }
