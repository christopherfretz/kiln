void f(int);
void f(int);
void g() { f(1); }
template <class T> class C { friend void fresh(int); };
void fresh(int);
void fresh(int);
void h() { fresh(1); }
