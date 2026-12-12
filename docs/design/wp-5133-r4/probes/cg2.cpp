void cl(int*);
template<class T> int f7() { void cl2(int*); int v __attribute__((cleanup(cl2))) = 0; int w __attribute__((cleanup(cl))) = 0; return 0; }
int u7 = f7<int>();
void cl2(int*) {}
template<class T> struct C { static void sf(int*) {} int g() { int v __attribute__((cleanup(sf))) = 0; return 0; } };
int u8 = C<int>().g();
template<class T> int f9() { struct L { static void lf(int*) {} int m() { int v __attribute__((cleanup(lf))) = 0; return 0; } }; return L().m(); }
int u9 = f9<int>();
