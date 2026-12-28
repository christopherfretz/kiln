constexpr int f(int);
template<class T> auto t(){ static const int v=f(0); const int* p=&v; return *p; }
int early=sizeof(t<long>());
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return t<int>()+t<long>()/5; }
