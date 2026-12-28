namespace N { extern int arr[]; int*q=arr+2; int arr[3]={1,2,3}; struct P{int a,b;}; constexpr int f(int); P p{f(0),1}; const P r=P{f(0),1}; constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } }
int main(){ return *N::q+N::p.a+N::r.a; }
