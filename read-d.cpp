int run() { return 7; }
extern const int v;
static const int m = v + 1;
void g(); void h() { if (m) g(); }
void g() {}
extern const int v = 4;
int k = __builtin_constant_p(m) ? 6 : run();
int main() { return k; }
