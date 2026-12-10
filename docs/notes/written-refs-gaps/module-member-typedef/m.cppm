export module m;
export {
template <class T> struct TrB { using type = int; };
template <class T> struct N { using bad = typename TrB<T>::type; };
using p = N<long>::bad;
}
