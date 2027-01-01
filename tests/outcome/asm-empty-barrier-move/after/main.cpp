#include "vend.h"
namespace acme::proj {
struct Control {
  legacy::vend::Date date(int) const { return legacy::vend::Date{}; }
  void clear(int i) { flags[i] = false; WRITE_SYNC(); }
  bool flags[4] = {};
};
}
int main() { acme::proj::Control c; c.clear(1); return c.flags[1] ? 1 : c.date(0).d; }
