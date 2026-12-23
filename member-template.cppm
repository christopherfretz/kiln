export module m;
template <class T> struct C { template <class U> struct D; };
export { template <class T> template <class U> struct C<T>::D<U *> {}; }
