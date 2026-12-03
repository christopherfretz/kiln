// Named-module interface for ../internal-var-init-static-getter-run.cpp (WP-4165):
// the common `static int s = bump(); export int get() { return s; }` shape
// whose dynamic initializer clang 19 and 22 re-run in importers and
// implementation units, whereas C++ and kiln initialize `s` once here.
export module ivsg;

int count = 0;
int bump() { return ++count; }
static int s = bump();

export int get() { return s; }
export int get_count() { return count; }
export int impl_touch();
