struct A{ int x; constexpr A():x(1){} constexpr ~A(); };
const A v;
constexpr A::~A(){}
int main() { return v.x; }
