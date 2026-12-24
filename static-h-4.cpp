static int h();
struct A { friend int h(); };
static int h() { return 1; }
int t() { int h(); return h(); }
int main() { return t() - 1; }
