static int h();
template<class T> struct A { friend int h(); };
static int h() { return 1; }
int main() { return h() - 1; }
