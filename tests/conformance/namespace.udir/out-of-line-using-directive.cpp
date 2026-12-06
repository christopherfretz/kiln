// [namespace.udir]/2: a block-scope directive uses its lexical namespace.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 51:49 error "reference to 'None' is ambiguous"
//@ diag: 49:5 note "candidate found by name lookup is 'None'"
//@ diag: 32:13 note "candidate found by name lookup is 'legacy::fs::None'"
//@ diag: 52:52 error "reference to 'Deep' is ambiguous"
//@ diag: 49:16 note "candidate found by name lookup is 'Deep'"
//@ diag: 32:23 note "candidate found by name lookup is 'legacy::fs::Deep'"
//@ diag: 53:46 error "reference to 'Free' is ambiguous"
//@ diag: 49:27 note "candidate found by name lookup is 'Free'"
//@ diag: 32:33 note "candidate found by name lookup is 'legacy::fs::Free'"
//@ diag: 54:55 error "reference to 'Block' is ambiguous"
//@ diag: 49:38 note "candidate found by name lookup is 'Block'"
//@ diag: 32:43 note "candidate found by name lookup is 'legacy::fs::Block'"
//@ diag: 55:75 error "reference to 'Lambda' is ambiguous"
//@ diag: 49:50 note "candidate found by name lookup is 'Lambda'"
//@ diag: 32:54 note "candidate found by name lookup is 'legacy::fs::Lambda'"
//@ diag: 56:63 error "reference to 'External' is ambiguous"
//@ diag: 50:5 note "candidate found by name lookup is 'External'"
//@ diag: 29:33 note "candidate found by name lookup is 'outside::External'"
//@ diag: 57:52 error "reference to 'Version' is ambiguous"
//@ diag: 50:33 note "candidate found by name lookup is 'Version'"
//@ diag: 44:31 note "candidate found by name lookup is 'legacy::files::Version'"
//@ diag: 73:74 error "reference to 'Init' is ambiguous"
//@ diag: 72:5 note "candidate found by name lookup is 'Init'"
//@ diag: 69:39 note "candidate found by name lookup is 'legacy::fs::Init'"
namespace outside { enum Flag { External = 1 }; }
namespace legacy {
namespace fs {
enum Flag { None = 3, Deep = 4, Free = 5, Block = 6, Lambda = 7, Nested = 8 };
}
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
namespace files { enum Flag { Version = 9, Local = 10, Home = 11 }; }
struct I { static int f(); static int local(); static int home(); };
}
}

int None = 40, Deep = 40, Free = 40, Block = 40, Lambda = 40;
int External = 40, Nested = 40, Version = 40, Local = 40, Home = 40;
int legacy::W::f() { using namespace fs; return None; }
int legacy::W::X::f() { using namespace fs; return Deep; }
int legacy::f() { using namespace fs; return Free; }
int legacy::W::block() { { using namespace fs; return Block; } }
int legacy::W::lambda() { return []() -> int { using namespace fs; return Lambda; }(); }
int legacy::W::external() { using namespace ::outside; return External; }
int legacy::I::f() { using namespace files; return Version; }

namespace legacy {
int W::nested() { using namespace fs; return Nested; }
int I::local() { using namespace files; return Local; }
inline namespace v1 {
int I::home() { using namespace files; return Home; }
}
}


namespace legacy {
namespace fs { enum InitializerFlag { Init = 4 }; }
struct InitHolder { static int value; };
}
int Init = 40;
int legacy::InitHolder::value = []() -> int { using namespace fs; return Init; }();
