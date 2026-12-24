template <class U> struct Y { int i = U::nope; };
template <class T> int f() { return __is_nothrow_constructible(Y<int>) ? 1 : 2; }
int main() { return 3; }
