template <int> struct Tag {};
template <int N> char ov(Tag<N>, ...);
template <class T, class U> struct X {};
template <class T, int N> using A = X<T, decltype(ov(Tag<N>()))>;
template <class T> void f1(A<T, 0> *);
int ov(Tag<0>);
template <class T> int f2(A<T, 0> *) { return 1; }
template <class T> int f2(...) { return 2; }
int main() { X<int, int> x; return f2<int>(&x); }
