// A variable template initializer has its own numbering context and
// closure prefix (v<int>M), unaffected by the default-argument rule.
template<class T> auto v = [] { return 8; };
template<class F> int call(F f) { return f(); }
int use() { return call(v<int>); }
