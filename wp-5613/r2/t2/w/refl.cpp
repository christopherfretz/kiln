struct S { int size; };
struct No {};
template <class T> consteval bool whole() { return ^^T::size == ^^S::size; }
template <class T> consteval int twin(T t) { return t.size; }
template <class T, class = void> struct P { static constexpr int v = 0; };
template <class T> struct P<T, decltype((void)^^T::size)> { static constexpr int v = 1; };
static_assert(whole<S>());
static_assert(twin(S{3}) == 3);
static_assert(P<S>::v == 1);
