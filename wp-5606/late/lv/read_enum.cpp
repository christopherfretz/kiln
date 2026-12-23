enum E { A, B = 3 }; const int k = (int)E(5); int g() { const int v = k == 5 ? (__builtin_is_constant_evaluated() ? 30 : 55) : 1; return v; }
int main() { return g(); }
