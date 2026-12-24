// Read as text, from a precompiled header and as a module's interface: a
// unit that uses these variables answers for them itself.
constexpr int k = 5;
inline const int over = 2147483647 + 1;
template <class T> struct X { static int m, n, o, p; static T *q; };
template <class T> int X<T>::m = k + 1;
template <class T> int X<T>::n = 2147483647 + k;
template <class T> int X<T>::o = __builtin_abs(-1);
template <class T> int X<T>::p = 1 < 2;
template <class T> T *X<T>::q = nullptr;
template <class T> T v = 1.0 / 0.0;
inline int table[2] = {k, 6};
extern "C" void later();
inline void (*to_later)() = later;
extern int lost __attribute__((nosuch));
template <class T> __attribute__((nosuch)) int lost_template = 1;
extern int kept;
