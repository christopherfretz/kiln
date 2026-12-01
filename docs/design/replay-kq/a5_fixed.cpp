namespace acme { int f(); namespace a { int g(); } }
int h() { return ::acme::a::g(); }
