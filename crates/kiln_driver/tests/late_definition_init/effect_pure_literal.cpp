constexpr int f(int); constexpr int k = 3;
int peek(); int peek(); int early = peek();
__attribute__((pure)) constexpr int operator""_k(unsigned long long x) { return f(3); } static int v = 1_k;
constexpr int f(int x) { return x + 7; }
int peek() { return v; }
int main() { return early + v; }
