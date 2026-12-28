constexpr int g();
template <class T> int f() { static int s = g(); return s; }
extern template int f<int>();
int early() { return f<int>(); }
template int f<int>();
constexpr int g() { return 5; }
int main() { return f<int>(); }
