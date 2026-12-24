// the name exists only in the object's class: valid.
struct OB { int m() { return 2; } };
struct Has : OB { struct legacy { using B = OB; }; };
struct P { Has* p; Has* operator->() { return p; } };
int main() { Has h; P p{&h}; return p->legacy::B::m(); }
