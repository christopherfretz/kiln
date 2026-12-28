extern const int c; int log;
struct A { int x; ~A() { log = x; } };
static A v = {c};
const int c = 5;
int main() { return v.x; }
