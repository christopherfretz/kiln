export module m;
template <class T> struct C;
export { template <class T> struct C<T *> {}; }
