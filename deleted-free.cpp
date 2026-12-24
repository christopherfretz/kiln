// The free-function twin: clang 22/19 reject (they go on after a deleted call); main and g++ 13/14/16.1 accept.
template <class T> struct Tr { static_assert(sizeof(T) == 0, "TRAP"); };
struct Ok {}; struct Del {};
void f(Ok); void f(Del) = delete; template <class T> void f(Tr<T>);
template <class T, class...> using First = T;
template <class... U> auto q(int) -> First<int, decltype(f(U()))...>;
template <class... U> long q(...);
static_assert(sizeof(q<Ok, Del, Tr<int>>(0)) == sizeof(long));
int main() {}
