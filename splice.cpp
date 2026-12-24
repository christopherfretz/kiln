// A member access through a class's operator->, then a failure. The `->` was applied in all three.
template <class T> T dv() noexcept;
template <class...> using void_t = void;
struct S { int size; };
struct Z { int other; };
struct ToZ { Z *operator->(); };
template <class T, class = void> struct A { static constexpr bool v = false; };
template <class T> struct A<T, void_t<decltype(dv<T>()->[:^^S::size:])>> { static constexpr bool v = true; };
template <class T, class = void> struct B { static constexpr bool v = false; };
template <class T> struct B<T, void_t<decltype(dv<T>()->size)>> { static constexpr bool v = true; };
static_assert(!A<ToZ>::v && !B<ToZ>::v);
