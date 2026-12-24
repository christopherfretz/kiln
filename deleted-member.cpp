// Valid. Main 27ffcc88e rejects at 22 and 19 (C++17 and 20): the static_assert of Tr<int> is a hard error.
// clang 22/19 and g++ 13/14/16.1 accept.
template <class T> struct Tr { static_assert(sizeof(T) == 0, "TRAP"); void f(int); };
struct Ok { void f(int); };
struct DelF { void f(int) = delete; };
template <class T, class...> using First = T;
template <class... U> auto q(int) -> First<int, decltype(U().f(1))...>;
template <class... U> long q(...);
static_assert(sizeof(q<Ok, DelF, Tr<int>>(0)) == sizeof(long));
int main() {}
