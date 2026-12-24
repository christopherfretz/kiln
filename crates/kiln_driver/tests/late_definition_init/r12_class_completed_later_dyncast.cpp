struct B; struct A; extern A& ra;
struct A { int x=4; constexpr int get() const; }; extern const A a;
int v = a.get();
constexpr int A::get() const { return x; }
constexpr A a{};
int main() { return v; }
