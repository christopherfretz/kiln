int h(); int k(); inline int m() { return 3; } extern int v; int plain();
template<class T> int t() { int h(); extern int v; int m(); return h() + v + m(); }
template<class T> struct C { friend int k(); };
C<int> c;
int w = t<int>();
int h() { return 1; }
int k() { return 2; }
int v = 4;
int plain() { return 5; }
