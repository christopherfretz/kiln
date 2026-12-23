extern "C" int printf(const char *, ...); int nd;
struct It { int p; constexpr It(int q):p(q){} constexpr ~It(){ if(!__builtin_is_constant_evaluated()) ++nd; } };
void f(){ constexpr It a(1); } void g(){ static constexpr It a(1);} int main(){ f(); printf("%d\n",nd); g(); printf("%d\n",nd);}
