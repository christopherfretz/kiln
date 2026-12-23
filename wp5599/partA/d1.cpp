namespace e { struct E { int v; }; }
inline bool operator==(e::E, e::E) { return true; }
template <class T> struct L { e::E m; bool operator==(const L&) const = default; };
int main() { return L<int>{} == L<int>{} ? 7 : 50; }
