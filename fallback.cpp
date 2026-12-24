template <class...> using V = void; struct A { int x; }; extern "C" int printf(const char *, ...);
template <bool, class T> struct E {}; template <class T> struct E<true, T> { using type = T; };
template <bool B, class T> using Et = typename E<B, T>::type;
#define X (sizeof(V<decltype(T::x)> *) != 0)
template <class T> class Pv { using type = T; template <bool B, class U> friend struct Acc; public: Pv() {} template <bool B> using P = Et<B, typename Pv<T>::type>; };
class Ow { template <class T> struct Z { private: using type = T; friend class Ow; }; public: template <bool B, class T> using P = typename E<B, typename Z<T>::type>::type; };
template <class T> Ow::P<X, long> k(T *); template <class T> Ow::P<true, long> k(T *);
template <class T> decltype(k((T *)0)) probe(int); template <class T> char probe(...);
int main() { printf("%d\n", (int)sizeof(probe<A>(0))); }
