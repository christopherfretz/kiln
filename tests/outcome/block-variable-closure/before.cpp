template<class C> bool pick(C c) { return c(1, 2); }
auto cmp = [](int a, int b) { return a < b; };
bool r = pick(cmp);
