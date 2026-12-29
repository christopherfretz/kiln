struct A { int a; char t; };
struct B { int b; };
struct C : A, B { int c; };
int last(C& c) { return c.c; }
int tag(C& c) { return c.t; }
