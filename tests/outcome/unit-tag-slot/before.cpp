static struct { int n; } slot[2];
namespace lib {
void reset() { slot[1].n = 0; }
inline int g() { return 7; }
}
int main() { lib::reset(); return lib::g() - 7; }
