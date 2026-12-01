namespace legacy { int f(); namespace a { int g(); } }
int h() { return legacy::a::g(); }
