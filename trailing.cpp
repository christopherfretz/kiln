template <class T> struct Trap { static_assert(sizeof(T) == 0, "TRAP"); using type = int; };
template <class T> using A = typename Trap<T>::type;
struct B {};
template <class T> auto q(int) -> decltype(sizeof(typename T::x) + sizeof(A<T>));
template <class T> long q(...);
long b = sizeof(q<B>(0));
