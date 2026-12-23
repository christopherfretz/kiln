constexpr int g();
template <class T> int f() { static int s = g(); return s; }
int early() { return f<int>(); }
constexpr int g() { return 5; }
template int f<int>();
int main() { return f<int>(); }
