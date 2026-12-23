export module m;
export template <class T> struct C;
extern "C++" { template <class T> struct C<T *> {}; }
