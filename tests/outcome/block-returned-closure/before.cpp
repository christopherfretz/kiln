inline auto mk() { return [](int x) { return x + 1; }; }
int f() { return mk()(1); }
