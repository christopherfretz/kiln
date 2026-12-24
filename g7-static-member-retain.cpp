struct S { __attribute__((retain)) static int v; };
int S::v = 1;
