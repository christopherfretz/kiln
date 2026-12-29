inline auto mk() { return [n = 1L] { return n; }; }
int f() { return sizeof(mk()); }
