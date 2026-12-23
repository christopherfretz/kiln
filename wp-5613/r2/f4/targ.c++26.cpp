using I = decltype(^^int);
struct S { int size; };
consteval bool ok(I) { return true; }
template <I> struct R { static constexpr bool v = true; };
template <class T> concept C = R<^^T::size>::v;
template <class T> requires(R<^^T::size>::v) int q(T) { return 1; }
int a = q(S{});
int c = C<S>;
