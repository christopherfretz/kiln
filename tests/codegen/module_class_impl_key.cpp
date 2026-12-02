// spec/modules.md §7, clang `isVTableExternal`: a module implementation
// unit defines the tables of a class attached to its module, strongly,
// when it defines the class's key function, used or not (L1); the tables
// of one whose key function it does not define only where used (L10; not
// L11). module_class_impl.cpp has the classes with no key function.
//@ module: mci=Inputs/mod_class_i.cppm
module mci;
struct L1 {
  virtual void f();
};
void L1::f() {}
struct L10 {
  virtual void f();
};
void use10() { L10 l; }
struct L11 {
  virtual void f();
  virtual void g();
};
void L11::g() {}
