static int h() { return 1; }
int go() { auto l = [](auto) { int h(); return h(); }; return l(1); }
int main() { return go() - 1; }
