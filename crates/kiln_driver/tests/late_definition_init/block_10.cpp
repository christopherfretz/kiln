extern "C++" constexpr int f(int);
extern "C++" int v=f(0);
extern "C" int w=f(0);
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return v==55&&w==55 ? 3 : 4; }
