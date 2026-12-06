// [namespace.udir]/2: route scopes follow the written namespace of a block.
//@ std: c++20
//@ written-refs: lexical-using-directives.refs
namespace outside { enum Flag { External = 1 }; }
namespace legacy {
namespace fs { enum Flag { None = 3 }; }
struct W {
  static int f();
  static int block();
  static int lambda();
  static int external();
  static int nested();
  struct X { static int f(); };
};
int f();
inline namespace v1 {
namespace files { enum Flag { Version = 9 }; }
struct I { static int f(); static int local(); static int home(); };
}
namespace transitive { using namespace fs; }
int chain();
namespace nearer { enum Flag { Near = 12 }; }
using namespace nearer;
int duplicate();
}

int legacy::W::f() { using namespace fs; return None; }
int legacy::W::X::f() { using namespace fs; return None; }
int legacy::f() { using namespace fs; return None; }
int legacy::W::block() { { using namespace fs; return None; } }
int legacy::W::lambda() { return [] { using namespace fs; return None; }(); }
int legacy::I::f() { using namespace files; return Version; }
int legacy::chain() { using namespace transitive; return None; }

int Near = 40;
int legacy::duplicate() {
  using namespace nearer;
  static_assert(Near == 12);
  return Near;
}
int None = 40, Version = 40;
namespace legacy {
int W::nested() {
  using namespace fs;
  static_assert(None == 3);
  return None;
}
int W::external() { using namespace ::outside; return External; }
int I::local() {
  using namespace files;
  static_assert(Version == 9);
  return Version;
}
inline namespace v1 {
int I::home() {
  using namespace files;
  static_assert(Version == 9);
  return Version;
}
}
}

namespace legacy {
namespace init_names { enum Flag { Init = 13 }; }
struct InitHolder { static int value; };
}
int legacy::InitHolder::value = [] { using namespace init_names; return Init; }();
