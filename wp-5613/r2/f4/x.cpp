template <int N> struct K { static constexpr int v = N; };
struct S { int size; static constexpr int k = 3; };
template <class T> requires(^^T::size == ^^S::size) int q(T) { return 1; }
int a = q(S{});
