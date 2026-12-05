// WP-4556, [temp.arg.template]. Alias template-template matching can
// perform lookup during argument conversion, before the alias has a key.
//@ std: c++20
//@ written-refs: alias-ttp-head-in-satisfaction.refs
//@ args: -fkiln-written-ref-keys

template<class T> T mk();
int *gq(...);
#ifdef RENAME_OVERLOAD
long *renamed_gq(int);
#else
long *gq(int);
#endif

template<int *> struct XP {};
template<class T, template<decltype(gq(mk<T>()))> class TT = XP>
using AT = T;
template<class T> concept KT = requires { typename AT<T>; };
template<class T> concept KTx = requires { typename AT<T, XP>; };
template<class T, template<int *> class TT = XP>
using Plain = T;
template<class T> concept Control = requires { typename Plain<T>; };

#ifdef RENAME_OVERLOAD
static_assert(KT<int> && KTx<int>);
#else
static_assert(!KT<int> && !KTx<int>);
#endif
static_assert(Control<int>);
