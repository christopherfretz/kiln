// Itanium C++ ABI §5.1.8 (WP-3954): the anonymous class's inline method claims a mangling ID
// before the static initializers' closures. The closure in decltype
// gets its ID when used. Local anonymous types in hidden() use a
// separate counter in the order their names are needed.
template<class T> int call(T f) { return f(); }

static struct {
  int f() { return 1; }
} unnamed_obj;

struct Before { decltype([] { return 8; }) n; };

namespace N {
struct Q { static int c; };
int Q::c = call([] { return 2; });
}

struct StatC { static const int k; };
const int StatC::k = call([] { return 3; });

namespace {
int hidden() {
  auto first = [] { return 4; };
  auto second = [] { return 5; };
  struct {
    int operator()() const { return 6; }
  } unnamed;
  return call(unnamed) + call(second) + call(first);
}
}
int use() {
  return unnamed_obj.f() + N::Q::c + StatC::k + call(Before{}.n) + hidden();
}
