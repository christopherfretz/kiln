constexpr int f(int);
int rd();
int early = rd();
int w = f(0);
constexpr int f(int){ return 30; }
int rd() { return w; }
int main() { return early; }
