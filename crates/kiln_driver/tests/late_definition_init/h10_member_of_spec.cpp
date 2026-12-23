constexpr int f(int);
template<class T> struct C{ auto s(){ static int v=f(T()); return v; } };
int x=sizeof(C<int>{}.s());
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return C<int>{}.s(); }
