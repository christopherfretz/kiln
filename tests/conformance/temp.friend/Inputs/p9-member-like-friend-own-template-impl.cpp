module mlf;
template <S<1> T> int head(T, X) { return 2; }
template <class T> int trailing(T, X) requires S<T, 1> { return 2; }
template <Same<int> T> int type(T, X) { return 2; }
template <class T> constexpr bool ambiguous = !requires(T t) { head(t, a); } &&
    !requires(T t) { trailing(t, a); } && !requires(T t) { type(t, a); };
static_assert(ambiguous<int>);
int sum() { return ::head(0, a) + ::trailing(0, a) + ::type(0, a); }
