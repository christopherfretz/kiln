struct OB { int m() { return 2; } }; struct W : OB { using type = OB; };
template<class T> struct C : T { int f() { return this->type::m(); } };
int main() { return C<W>().f(); }
