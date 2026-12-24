template <class U> struct Y { int i = U::nope; };
struct Z { Y<int> y; };
template <class T> int f() { return __is_nothrow_constructible(Z) ? 1 : 2; }
int main() { return 3; }
