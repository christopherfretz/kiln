extern const int c;
struct A { int x; constexpr ~A() {} };
static A v = {c};
const int c = 5;
int main() { return v.x; }
