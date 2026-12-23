namespace N { constexpr int f(int); int*p=new int(f(0)); int v=f(0)+1; double d=f(0); int*q=&v; bool b=f(0)==55; constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } }
int main(){ return N::v+(N::d==55)+N::b+*N::p-*N::q; }
