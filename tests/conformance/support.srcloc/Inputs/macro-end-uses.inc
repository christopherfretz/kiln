// The body of macro-end-{textual,pch,header-unit}-run.cpp.
#include <cstdio>
#include <cstring>
#define ID(...) __VA_ARGS__
static void show(const char *n, P p) { const char *b = std::strrchr(p.f, '/'); std::printf("%s %u:%u:%s\n", n, p.l, p.c, b ? b + 1 : p.f); }
int main() {
  constexpr P u1 = ID( pos()  ); show("u1", u1); show("u1r", ID( pos()  ));
  constexpr P u2 = ID(
    sl()  ); show("u2", u2); show("u2r", ID( sl()  )); show("u2h", HID( sl()  ));
  constexpr P u3 = ID( ag(Agg{})  ); show("u3", u3); show("u3r", ID( ag(Agg{})  )); show("u4", ID( from(Agg{}.s)  ));
  show("h1", h1); show("h2", h2); show("h3", h3()); show("h3b", h3b()); show("h4", h4<int>()); show("h5", h5<int>()); show("h6", h6(1)); show("h6i", ID( h6(1)  )); show("h7", h7()); show("h8", h8()); show("u5", u1);
  std::printf("%d %d %d\n", h9, N<47>::v, (int)sizeof(HA));
}
