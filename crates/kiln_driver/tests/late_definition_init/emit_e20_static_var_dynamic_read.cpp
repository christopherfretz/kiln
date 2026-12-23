constexpr int g();
static const int v = g();
int early() { return v; }
constexpr int g() { return 5; }
int main() { return v + early(); }
