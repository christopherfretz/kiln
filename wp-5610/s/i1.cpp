struct M { int v; };
template <class T> bool operator==(const T&, Undef);
bool f(M a) { return 1 == a; }
