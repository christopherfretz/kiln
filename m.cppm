export module m;
export {
template <class T, int N> struct ic { };
template <class A, class B> using f = ic<A, __builtin_LINE()>;
extern f<int, char> *x;
}
