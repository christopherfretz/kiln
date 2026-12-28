// The first use of `v<S>` is written in a template before `size` of `S` is declared, but instantiated after it. No
// mark.
template <class T> int v = size(T());
template <class T> struct Uses { static constexpr int *use = &v<T>; };
struct S {};
constexpr int size(S) { return 5; }
int main() { return *Uses<S>::use; }
