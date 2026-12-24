struct A{ int x; constexpr A(int a):x(a){} constexpr ~A(); };
const A&r=A(3); A&&rr=A(4);
constexpr A::~A(){}
int main() { return r.x+rr.x; }
