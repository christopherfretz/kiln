// Mangling differential: GNU `abi_tag` with no arguments on an inline
// namespace tags with the namespace's name (clang `handleAbiTagAttr`):
// a function returning a type declared there carries the tag
// (`_Z1fB7__test1v`), as does a local class's member
// (`_ZZ1fB7__test1vEN1T1gB7__test2Ev`) and its static local and guard
// (spec/abi.md §8.15, WP-3844). Reduced from GCC's g++.dg/abi/abi-tag18.C.
struct X { ~X(); };
X::~X() {}
inline namespace __test1 __attribute__((abi_tag)) { struct A1 { }; }
inline namespace [[gnu::abi_tag]] __test2 { struct A2 { }; }
inline A1 f() {
  struct T {
    A2 g() {
      static X x;
      return A2();
    }
  };
  T().g();
  return A1();
}
A1 use() { return f(); }
