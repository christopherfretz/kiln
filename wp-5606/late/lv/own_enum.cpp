enum E { A, B = 3 }; int g() { const int v = (int)E(5) == 5 ? (__builtin_is_constant_evaluated() ? 30 : 55) : 1; return +v; }
int main() { return g(); }
