inline auto mk() { return [](int x) { return x + 2; }; }
int f() { return mk()(1); }
