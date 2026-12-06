#if FLIP
#include "z.h"
#include "x.h"
#else
#include "x.h"
#include "z.h"
#endif
struct Fixed { using type = int; };
template<auto V, class F, class D = typename F::type> struct ValueKey {};
template<class T> using FromHeaders = ValueKey<(f(0) + sizeof(T)), Fixed>;

struct X {};
int fx(X);
#if FLIP
struct Unrelated { friend int fx(X); };
#endif
template<class T> using FromFriend = ValueKey<(fx(X{}) + sizeof(T)), Fixed>;

#if FLIP
template<class T, class F, class D> struct Fw;
#endif
template<class T, class F, class D = typename F::type> struct Fw {};
#if !FLIP
template<class T, class F, class D> struct Fw;
#endif
template<class T> using FromForward = Fw<T, Fixed>;
