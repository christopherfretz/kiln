template<class U> struct C { int v; C(int x = 1); };
template<> inline C<int>::C(int x) : v(x + 10) {}
int main(){ return C<int>{}.v == 11 ? 0 : 1; }
