constexpr int f(int);
const int &r=f(0);
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return r; }
