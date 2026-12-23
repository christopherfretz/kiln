auto lam = [](long) { return 1; };
constexpr auto r = ^^lam;
int f(){ auto loc = [](long) { return 1; }; constexpr auto q = ^^loc; return 0; }
int g(){ return (&lam) != nullptr; }
