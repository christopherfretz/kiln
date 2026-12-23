export module m;
namespace N { export template <class T> struct C; export template <class T> struct C<T *> {}; }
