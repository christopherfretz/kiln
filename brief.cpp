// The brief's program. clang 22 / 19 and g++ 13 / 14 / 16.1 accept it, main rejects it
// (d<N> is chosen although the lambda's clause is false).
struct N { static constexpr bool v = false; };
template<class T> int d(T *) requires ([](T *p) requires (T::v) { return 1; }((T *)nullptr) == 1) { return 1; }
template<class T> char (&d(...))[9];
static_assert(sizeof(d<N>((N *)nullptr)) == 9);
