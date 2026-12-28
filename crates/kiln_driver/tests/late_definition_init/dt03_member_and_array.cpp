struct A{ int*p; constexpr A():p(new int(3)){} constexpr ~A(); constexpr int g()const{return *p;} };
struct B{ int x=2; constexpr ~B(); }; struct C{ B b; int y=1; }; C c; static C cs[2]{};
constexpr B::~B(){}
constexpr A::~A(){delete p;}
int main() { return c.y+cs[1].b.x; }
