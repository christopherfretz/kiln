int x; constexpr int f(int n){ int s=0; for(int i=0;i<n;++i) s+=i&3; return s+x; } int g(){ static const int v=f(100000); return v+1; }
