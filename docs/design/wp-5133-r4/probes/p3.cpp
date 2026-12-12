template<void(*)()> struct Y {};
void ga();
template<class T> int f1() { void ga(); Y<&ga> y; (void)y; return 0; }
int u1 = f1<int>();
template<class T> int f2() { void gb(); Y<&gb> y; (void)y; return 0; }
int u2 = f2<int>();
void gb() {}
template<class T> int f3() { void gc(); Y<&gc> y; (void)y; return 0; }
int u3 = f3<int>();
template<class T> int f4() { void gd(); gd(); return 0; }
int u4 = f4<int>();
void gd() {}
template<class T> int f5() { void ge(); return [](auto) { Y<&ge> y; (void)y; return 0; }(1); }
int u5 = f5<int>();
void ge() {}
template<class T> int f6() { void gf(); Y<&gf> y; (void)y; return 0; }
void gf() {}
void cl(int*);
template<class T> int f7() { void cl2(int*); int v __attribute__((cleanup(cl2))) = 0; int w __attribute__((cleanup(cl))) = 0; return 0; }
int u7 = f7<int>();
void cl2(int*) {}
