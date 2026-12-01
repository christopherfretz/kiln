namespace acme { int f(); namespace a { int g(); } }
int h() { return legacy::a::g(); }
