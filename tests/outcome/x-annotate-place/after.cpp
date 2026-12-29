#line 1 "unit.cpp"
int first() { __attribute__((annotate("a"))) int x = 0; return x; }



int local() { __attribute__((annotate("a"))) int x = 0; return x; }
int fixed() { __attribute__((annotate("a"))) static int x = 0; return x; }
int parameter(__attribute__((annotate("a"))) int x) { return x; }
__attribute__((annotate("a"))) int function() { return 1; }
int changed() { __attribute__((annotate("b"))) int x = 0; return x; }
int none() { int x = 0; return x; }
#line 40
__attribute__((annotate("a"))) int redeclared();
int same_line() { __attribute__((annotate("a")))    int x = 0; return x; }



int redeclared() { return 1; }
#line 50 "other.cpp"
__attribute__((annotate("a"))) int other_file() { return 1; }
