int x; constexpr int f(int n){ int s=0; for(int i=0;i<n;++i) s+=i&3; return s; } int g(){ return 0; }
