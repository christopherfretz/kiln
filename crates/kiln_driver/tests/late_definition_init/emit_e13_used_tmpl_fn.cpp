constexpr int g();
template <class T> [[gnu::used]] int f() { static int s = g(); return s; }
int early() { return f<int>(); }
constexpr int g() { return 5; }
int main() { return f<int>(); }
