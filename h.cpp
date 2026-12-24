struct Y { static constexpr bool v = true, w = true; };
template<class T> concept C1 = T::v;
template<class T> concept C2 = T::w && sizeof(T) < 100;
#define DEF(PICK, TAG) template<class T> requires PICK<T> auto f(T, TAG t) { return t; }
DEF(C1, int)
DEF(C2, int *)
int i = f(Y(), 1); int *p = f(Y(), &i);
