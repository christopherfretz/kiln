// The reverse direction: d is wrongly NOT viable on main. All others accept.
struct N { static constexpr bool v = false; };
template<class T> int d(T *) requires (!requires { [](T *) requires (T::v) { return 1; }((T *)nullptr); });
template<class T> char (&d(...))[9];
static_assert(sizeof(d<N>((N *)nullptr)) == 4);
