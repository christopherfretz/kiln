struct A { int a; };
struct B { int b; char t; };
struct C : A, B { int c; };
int last(C& c) { return c.c; }
int tag(C& c) { return c.t; }
