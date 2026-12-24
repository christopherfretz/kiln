int g(int x);
int h() { { int g(int x = 1); } { int g(int x); return g(); } }   // ill-formed: no default argument is visible here
