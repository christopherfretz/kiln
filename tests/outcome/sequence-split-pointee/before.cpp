namespace n {
struct C;
int d(C&);
int a(C& c) { return d(c); }
struct C { int a; };
}
