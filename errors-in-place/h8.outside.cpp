template <class U> struct Y { int i = U::nope; };
constexpr int v = __is_nothrow_constructible(Y<int>) ? 1 : 2;
int main() { return v; }
