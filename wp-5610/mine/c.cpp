struct M { int v; };
struct L;
bool operator==(const M&, M);
bool operator==(const L&, const L&);
struct L { M m; friend bool operator==(const L&, const L&); };
bool operator==(const L&, const L&) = default;
bool operator==(const M&, M) { return true; }
int main() { return L{} == L{} ? 7 : 50; }
