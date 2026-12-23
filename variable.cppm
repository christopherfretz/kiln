export module m;
template <class T> constexpr int v = 1;
export { template <class T> constexpr int v<T *> = 2; }
