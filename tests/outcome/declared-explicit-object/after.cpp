struct S { long a; void f(this int); };
void g() { void (*q)(int) = &S::f; q(1); }
