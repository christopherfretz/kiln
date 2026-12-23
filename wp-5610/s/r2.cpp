struct I;
struct M { int v; };
int operator!=(const M&, long);
template <class T> I operator==(const T&, char*) { return {}; }
int k = M{} != 1;
