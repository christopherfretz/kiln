struct S{ static const int a; };
int v = S::a;
const int S::a = 9;
int main() { return v; }
