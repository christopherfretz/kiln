struct I;
struct M { int v; };
bool operator!=(long, const M&);
template <class T> I operator==(const T&, char*) { return {}; }
bool k = 1 != M{};
