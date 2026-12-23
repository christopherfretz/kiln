constexpr int f(int n){ int s=0; for(int i=0;i<n;++i) s+=i&3; return s; } template<int> int t(){ const int v=f(100000); return v+1; } int g(){ return t<1>()+t<2>()+t<3>(); }
