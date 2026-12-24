// Temporaries of variables that are emitted where they are used: static data,
// except of a class with a destructor, whose object a start-up function or the
// first call constructs.
extern "C" int printf(const char *, ...);
struct D { int v; constexpr D(int x) : v(x) {} constexpr ~D() {} };
struct N { int v; constexpr N(int x) : v(x) {} };
#define F (1. / 0. > 0 ? (__builtin_is_constant_evaluated() ? 1000 : 5000) : 0)
template <class T> const T &tv = T(F);
template <class T> struct M { static const T &r; };
template <class T> const T &M<T>::r = T(F);
inline const D &iv = D(F);
inline const N &in = N(F);
template <class T> int loc() { static const T &l = T(F); return l.v; }
template <class T> int tloc() { thread_local const T &l = T(F); return l.v; }
inline int iloc() { static const D &l = D(F); return l.v; }
int main() { printf("%d %d %d %d %d %d %d %d %d %d %d\n", tv<D>.v, tv<N>.v, M<D>::r.v, M<N>::r.v, iv.v, in.v, loc<D>(), loc<N>(), tloc<D>(), tloc<N>(), iloc()); }
