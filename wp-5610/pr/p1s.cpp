struct M { int v; };
struct L;
bool operator==(const L&, const L&);   // swapped with the line above, it was accepted
bool operator==(const M&, M);
struct L { M m; friend bool operator==(const L&, const L&); };
bool operator==(const L&, const L&) = default;
