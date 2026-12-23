// A hard error in every other compiler (the clause has type int); main accepts silently.
struct S { static constexpr bool v = true; };
template<class T> int d(T *) requires ([](T *) requires (T::v + 0) { return 1; }((T *)nullptr) == 1);
int a = sizeof(d((S *)nullptr));
