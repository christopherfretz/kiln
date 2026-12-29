template<class T> struct S { T t; };
void f() { struct L; S<L*> s; }
