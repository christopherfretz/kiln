struct X { double d; int a[]; };
X y = {1.0 / 0.0, {2, 3}};
X z = {1.0, {2, 1.0 / 0.0 > 0}};
int main() { return y.a[1] * 10 + z.a[1]; }
