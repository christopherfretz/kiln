constexpr int g();
template <class T> int f() { static int s = g(); return s; }
template int f<int>();
int early = f<int>();
constexpr int g() { return 5; }
int main() { return f<int>() + early * 10; }
