namespace n { struct M {}; template <class T> Undef f(T, int); template <class T> void f(T, Undef); }
int f(n::M, int);
int x = f(n::M{}, 1);
