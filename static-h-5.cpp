static int h() { return 1; }
template<class T> struct A { int m() { int h(); return h(); } friend int h(); int k() { return h(); } };
int main() { return A<int>().k() - 1; }
