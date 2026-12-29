void g(int);
void g(int x = [] { struct L { __attribute__((used)) static int k() { return 1; } }; return L::k(); }());
void g(int) {}
