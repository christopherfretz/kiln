// WP-5674: a specialization with [[gnu::used]] whose definition has no
// initializer is emitted without a reference in the emitted code when its
// definition was instantiated (`k`, `l`, `late`: odr-used, by a function that
// is not emitted) or is an explicit specialization, not when it is only named.
template<class T> [[gnu::used]] T k;
inline int never_emitted() { return k<int>; }
template<class T> [[gnu::used]] T l;
template<class T> int body() { return l<T>; }
inline int never_emitted_either() { return body<int>(); }
struct M { template<class T> [[gnu::used]] static T late; };
inline int nor_this() { return M::late<int>; }
template<class T> [[gnu::used]] T M::late;
template<class T> int v = 1;
template<> [[gnu::used]] inline int v<int>;
template<class T> [[gnu::used]] T named;
unsigned long size = sizeof(named<int>);
