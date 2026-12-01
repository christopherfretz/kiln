namespace n { void f(int) = delete; void f(long); }
template <class T> constexpr bool c = requires(T t) { n::f(t); };
static_assert(!c<int>);
