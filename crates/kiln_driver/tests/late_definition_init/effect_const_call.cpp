constexpr int f(int); constexpr int k = 3;
int peek(); int peek(); int early = peek();
__attribute__((const)) constexpr int f(int); static int v = f(3);
constexpr int f(int x) { return x + 7; }
int peek() { return v; }
int main() { return early + v; }
