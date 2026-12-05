// [cpp.pragma]: `#pragma GCC visibility push(hidden)` in a PCH does not
// leak across the PCH boundary into the consumer; the consumer compiles and
// links cleanly without a matching pop (WP-4099).
//@ expect: run
//@ pch: Inputs/gcc-visibility-pch.h
int vis_fn() { return 40; }
int main() {
  PchHidden h;
  h.f();
  PchHiddenTmpl<int> t;
  t.g();
  return vis_fn() == 40 ? 0 : 1;
}
