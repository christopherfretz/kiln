template <class T, bool B = true> struct E;
template <class T> struct E<T, true> { int m; static int s; int g(); struct In { static int s; }; };
template <class T> struct C : E<T> { using eh = E<T>; int f() { eh::g(); return (*this).eh::g(); } };
template struct C<int>;
