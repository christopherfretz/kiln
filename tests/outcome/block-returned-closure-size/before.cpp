inline auto mk() { return [n = 1] { return n; }; }
int f() { return sizeof(mk()); }
