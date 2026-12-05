// WP-4588: a failed argument check accounts for dependent names in the
// template parameter head, even when there is no specialization to form.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-template-argument-lookup.refs

template<class T> T mk();
int *gq(...);
int gn(...);
#ifdef RENAME_OVERLOADS
long *renamed_gq(int);
long *renamed_gn(int);
#else
long *gq(int);
long *gn(int);
#endif

template<int *> struct XP {};
template<class T, template<decltype(gq(mk<T>()))> class TT = XP> struct CP {};
template<class T, template<decltype(gq(mk<T>()))> class TT = XP> constexpr int vp = 0;
template<class T, decltype(gn(mk<T>())) N = 1> struct CN {};
template<class T, decltype(gn(mk<T>())) N = 1> constexpr int vn = 0;

template<class T> concept KC = requires { typename CP<T>; };
template<class T> concept KV = requires { vp<T>; };
template<class T> concept KNC = requires { typename CN<T>; };
template<class T> concept KNV = requires { vn<T>; };
template<class T> concept KCE = requires { typename CP<T, XP>; };
template<class T> concept KNVE = requires { vn<T, 1>; };

template<class T, template<int *> class TT = XP> struct CleanC {};
template<class T, int N = 1> constexpr int clean_v = 0;
template<class T, T N = 1> struct PlainFailure {};
template<class T> concept CC = requires { typename CleanC<T>; };
template<class T> concept CV = requires { clean_v<T>; };
template<class T> concept CF = requires { typename PlainFailure<T>; };

#ifdef RENAME_OVERLOADS
static_assert(KC<int> && KV<int> && KNC<int> && KNV<int>);
static_assert(KCE<int> && KNVE<int>);
#else
static_assert(!KC<int> && !KV<int> && !KNC<int> && !KNV<int>);
static_assert(!KCE<int> && !KNVE<int>);
#endif
static_assert(CC<int> && CV<int> && !CF<int *>);
