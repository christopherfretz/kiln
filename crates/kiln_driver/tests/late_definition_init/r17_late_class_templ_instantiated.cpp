template<class T> struct W; 
constexpr int sz(const W<int>* p);
int v = sz(nullptr);
template<class T> struct W { int a[3]; };
constexpr int sz(const W<int>*){ return sizeof(W<int>); }
int main() { return v; }
