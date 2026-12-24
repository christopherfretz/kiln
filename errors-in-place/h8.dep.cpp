template <class U> struct Y { int i = U::nope; };
template <class T> using Id = T;
template <class T, class A> constexpr bool q = __is_nothrow_constructible(A);
int main() { return q<int, Y<int>> ? 1 : 2; }
