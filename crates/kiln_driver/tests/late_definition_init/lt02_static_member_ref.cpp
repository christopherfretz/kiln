constexpr int f(int);
struct S{ static const int &r; };
const int &S::r=f(0);
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return S::r; }
