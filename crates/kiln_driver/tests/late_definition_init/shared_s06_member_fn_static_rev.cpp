constexpr int f(int);
template<class T> struct C{ static auto s(){ static int v=f(0); return v; } };
int early=sizeof(C<long>::s());
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return C<int>::s()+C<long>::s()/5; }
