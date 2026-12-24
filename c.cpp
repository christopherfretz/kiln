// two chained operator->. 2 is right.
namespace legacy { struct B { int m() { return 1; } }; }
struct OB { int m() { return 2; } };
struct Has : legacy::B, OB { struct legacy { using B = OB; }; };
struct P { Has* p; Has* operator->() { return p; } };
struct Q { P p; P operator->() { return p; } };
int main() { Has h; Q q{{&h}}; return q->legacy::B::m(); }
