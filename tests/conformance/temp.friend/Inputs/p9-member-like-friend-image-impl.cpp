module mfi;
int before = g(0, constant) + g(0, type);

template <S<1> T> int g(T, Constant<1>) { return 30; }
template <Same<int> T> int g(T, Type<int>) { return 40; }

template <class T, class A> constexpr bool ambiguous = !requires(T t, A a) { g(t, a); };
static_assert(ambiguous<int, Constant<1>> && ambiguous<int, Type<int>>);

int own() { return before + ::g(0, constant) + ::g(0, type); }
