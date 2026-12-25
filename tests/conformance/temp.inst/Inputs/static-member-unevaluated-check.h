// WP-6004: see static-member-unevaluated.h.
#include <cstdio>
int main() {
  for (int i = 1; i != 13; ++i)
    std::printf("%d%c", started[i], " \n"[i == 9 || i == 12]);
  return !(named() && used() && sized());
}
