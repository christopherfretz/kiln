template <class T, bool B = true> struct E;
template <class T> struct E<T, true> { int m; static int s; int g(); struct In { static int s; }; };
template <class T> struct C : E<T> { using eh = E<T>; void f(C *x) { eh::g(); x->eh::~eh(); } };
template struct C<int>;
