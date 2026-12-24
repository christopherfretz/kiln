template <class U> struct Y { Y &operator=(const Y &) noexcept(U::nope); };
struct Z { Y<int> y; };
template <class T> using Id = T;
template <class T, class A> constexpr bool q = __is_nothrow_assignable(A &, const A &);
int main() { return q<int, Z> ? 1 : 2; }
