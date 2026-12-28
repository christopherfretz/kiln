struct S{ static const int a; };
int v = S::a;
constexpr int S::a = 9;
int main() { return v; }
