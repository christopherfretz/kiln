// kiln is RIGHT here (22, like clang 22 / 19 and g++ 13 / 14): this form shows no wrong value.
int g(int a, int b);
void other() { int g(int a, int b = 1); }
template <class T> int f() { int g(int a, int b); return requires(T t) { g(t); } ? 9 : 2; }
template <class T> constexpr int c() { int g(int a, int b); if constexpr (requires(T t) { g(t); }) return 9; else return 2; }
int main() { return f<int>() * 10 + c<int>(); }   // 22
