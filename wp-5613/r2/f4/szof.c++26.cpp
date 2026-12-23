using I = decltype(^^int);
struct S { int size; };
consteval bool ok(I) { return true; }
template <I> struct R { static constexpr bool v = true; };
template <class T> concept C = sizeof(^^T::size) > 1;
template <class T> requires(sizeof(^^T::size) > 1) int q(T) { return 1; }
int a = q(S{});
int c = C<S>;
