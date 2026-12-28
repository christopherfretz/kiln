constexpr int f(int); constexpr int k = 3;
int peek(); int peek(); int early = peek();
struct A { int x; }; __attribute__((pure)) constexpr A g(); static int v = g().x; constexpr A g() { return {10}; }
constexpr int f(int x) { return x + 7; }
int peek() { return v; }
int main() { return early + v; }
