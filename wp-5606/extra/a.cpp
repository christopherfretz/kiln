// refs, captures, ranges, nested: exit code compare
#include <initializer_list>
extern "C" int printf(const char*, ...);
#define CE (__builtin_is_constant_evaluated()?30:55)
constexpr int f(int);
struct It { const int*p; constexpr const int& operator*() const { return *p; } constexpr It& operator++(){ ++p; return *this; } constexpr bool operator!=(It o) const { return p!=o.p; } };
struct R { int a[2]; It begin() const { return {a}; } It end() const { return {a+2}; } };
int range(){ R r{{1,2}}; int s=0; for(const int& x : r) s+=x; for(const int x : {3,4}) { auto l=[=]{ return x; }; s+=l(); } return s; }
int nested(){ const int v=f(0); return [&]{ const int w=v; return [=]{ return w; }(); }(); }
int initcap(){ const int v=f(0); return [w=v]{ return w; }(); }
int cond(int n){ switch(const int v=f(0); n){ case 1: return v; } while(const int w=f(0)) return w; return 0; }
struct M { int m=30; int g(){ const int& r=m; const int c=m; auto l=[=]{ return r+c; }; return l(); } };
int uref(int p){ int& r=p; const int& cr=p; auto l=[&]{ return r+cr; }; return l(); }
int sref(){ static int s=7; int& r=s; return []{ return 1; }()+r; }
int srefcap(){ static int s=7; int& r=s; auto l=[]{ return r; }; return l(); }
template<class T> int tv(){ const T v=f(0); const auto w=v; return [=]{ return v+w; }(); }
int early=sizeof(tv<int>());
constexpr int inconst(int n){ const int v=n; const int& r=v; int a=0; for(const int i : {1,2}) a+=i*r; return a; }
static_assert(inconst(2)==6);
bool b(){ const bool v=f(0)==30; return v; }
int bits(){ const int v=f(0); switch(30){ default: return v; } }
int shadow(){ const int v=v?1:2; return 0; }
constexpr int f(int){ return CE; }
int fp(){ const int v=(int)(1.0/3.0*9); const bool n=(1.0/0.0)>1; return v+n; }
int big(){ const long long v=1LL<<40; const unsigned char c=300; return (int)(v>>38)+c; }
int main(){ int x=range(); printf("%d %d %d %d %d\n",x,nested(),initcap(),cond(1),cond(2)); printf("%d %d %d %d\n",M().g(),uref(4),sref(),srefcap()); printf("%d %d %d %d %d %d\n",tv<int>(),(int)b(),bits(),fp(),big(),inconst(3)); }
