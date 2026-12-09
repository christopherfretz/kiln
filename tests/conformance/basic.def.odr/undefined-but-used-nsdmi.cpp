// [basic.def.odr]/8, [class.mem.general]: a default member initializer is
// potentially evaluated only when a constructor or aggregate initialization
// uses it, so functions only named in an unused NSDMI are not odr-used and
// do not trigger -Wundefined-internal or -Wundefined-inline (WP-4977).
//@ expect: compile-ok
//@ std: c++23
//@ strict-diags
//@ args: -Wundefined-internal -Wundefined-inline

static int sf() { return 0; }
static int sf2();
inline int ih();
template <class T> int tf();

struct Q {
  int x = sf() + sf2() + ih() + tf<int>();
};
