constexpr int f(int);
int a[2]={f(0),2};
auto [x,y]=a;
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return x; }
