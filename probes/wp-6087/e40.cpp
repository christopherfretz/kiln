struct C { C(); C(const C &); C(int); ~C(); int n; };
template <int I> struct Id {};
template <class T> struct B { B(); B(int); };
int f(C); int f(int, C); C &operator+(const C &, const C &); C operator!(const C &); C &operator,(const C &, const C &);
void t(int a, bool k, C c, C *p) {
  C v = k ? C{} : C{(C{})}; (void)v;
}
