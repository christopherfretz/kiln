// The overload that `probe` finds by argument-dependent lookup is declared after the first use of `v<N::A>`.
namespace N { struct A {}; }
template <class T> constexpr auto probe(T t, int) -> decltype(size_hint(t), 1) { return 1; }
template <class T> constexpr int probe(T, long) { return 2; }
template <class T> int v = probe(T(), 0);
int first = v<N::A>;
namespace N { int size_hint(A); }
int main() { return v<N::A>; }
