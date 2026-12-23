struct M { int v; };
int operator!=(const M&, const M&);
template <class T> Undef operator==(const T&, const T&);
template <class T> bool operator==(const T&, Undef);
bool f(M a, M b) { return a != b; }
int k = M{} != M{};
