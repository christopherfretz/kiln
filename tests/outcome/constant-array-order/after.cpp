struct S { int m[3]; };
constexpr int a[3] = {1, 2, 3};
constexpr S s = {{1, 2, 3}};
int g(int i) { return a[i] + s.m[i]; }
