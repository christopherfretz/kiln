constexpr int g();
template <class T> int f();
template <> int f<int>() { static int s = g(); return s; }
constexpr int g() { return 5; }
int main() { return f<int>(); }
