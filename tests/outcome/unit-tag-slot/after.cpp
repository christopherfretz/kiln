static struct { int n; } slot[2];
namespace app {
void reset() { slot[1].n = 0; }
inline int g() { return 7; }
}
int main() { app::reset(); return app::g() - 7; }
