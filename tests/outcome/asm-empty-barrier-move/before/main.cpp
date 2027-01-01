#include "vend.h"
namespace legacy::proj {
struct Control {
  vend::Date date(int) const { return vend::Date{}; }
  void clear(int i) { flags[i] = false; WRITE_SYNC(); }
  bool flags[4] = {};
};
}
int main() { legacy::proj::Control c; c.clear(1); return c.flags[1] ? 1 : c.date(0).d; }
