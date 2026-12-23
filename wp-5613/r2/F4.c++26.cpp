struct S { int size; };
template <class T> requires(^^T::size != ^^int) int q(T) { return 1; }
int a = q(S{});
