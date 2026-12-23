using I = decltype(^^int);
struct S { int size; };
consteval bool ok(I) { return true; }
template <I> struct R { static constexpr bool v = true; };
template <class T> concept C = (^^T::size != ^^int) && ok(^^T::size);
template <class T> requires((^^T::size != ^^int) && ok(^^T::size)) int q(T) { return 1; }
int a = q(S{});
int c = C<S>;
