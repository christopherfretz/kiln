// All others reject the explicit instantiation; main accepts it.
struct N { static constexpr bool v = false; };
template<class T> int d(T *) requires ([](T *) requires (T::v) { return 1; }((T *)nullptr) == 1) { return 0; }
template int d(N *);
