static int h();
template<class T> int t() { int h(); return h(); }
int go() { return t<int>(); }
static int h() { return 1; }
int main() { return go() - 1; }
