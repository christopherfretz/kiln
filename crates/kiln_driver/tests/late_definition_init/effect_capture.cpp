constexpr int f(int); constexpr int k = 3;
int peek(); int peek(); int early = peek();
static auto l = [x = f(3)] { return x; }; 
#define v l()
constexpr int f(int x) { return x + 7; }
int peek() { return v; }
int main() { return early + v; }
