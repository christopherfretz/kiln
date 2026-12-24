struct B { static int f() { return 1; } };
template <class U> using Alias = B;
template <class... Ts> auto k(int) -> decltype((Alias<Ts>::f() + ... + 3)) { return 1; }
template <class... Ts> int k(...) { return 2; }
int main() { return k<int, long>(0); }
