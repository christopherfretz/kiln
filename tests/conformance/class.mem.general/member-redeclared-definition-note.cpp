// [class.mem.general]/5: select the note for the previous member declaration.
//@ std: c++26
//@ expect: compile-fail
//@ strict-diags
//@ diag: 27:3 error "constructor cannot be redeclared"
//@ diag: 26:3 note "previous definition is here"
//@ diag: 29:3 error "destructor cannot be redeclared"
//@ diag: 28:3 note "previous definition is here"
//@ diag: 31:8 error "class member cannot be redeclared"
//@ diag: 30:8 note "previous definition is here"
//@ diag: 33:8 error "static and non-static member functions with the same parameter types cannot be overloaded"
//@ diag: 32:15 note "previous definition is here"
//@ diag: 35:7 error "functions that differ only in their return type cannot be overloaded"
//@ diag: 34:8 note "previous definition is here"
//@ diag: 37:8 error "class member cannot be redeclared"
//@ diag: 36:8 note "previous definition is here"
//@ diag: 39:8 error "class member cannot be redeclared"
//@ diag: 38:8 note "previous definition is here"
//@ diag: 41:8 error "class member cannot be redeclared"
//@ diag: 40:8 note "previous declaration is here"
//@ diag: 43:24 error "duplicate member 'c'"
//@ diag: 42:24 note "previous declaration is here"
//@ diag: 45:14 error "duplicate member 'i'"
//@ diag: 44:14 note "previous declaration is here"
struct R {
  R() = default;
  R();
  ~R() = default;
  ~R();
  void deleted() = delete;
  void deleted();
  static void storage() {}
  void storage();
  void result() {}
  int result();
  void f() {}
  void f();
  void g() {}
  void g() {}
  void declared();
  void declared();
  static constexpr int c = 1;
  static constexpr int c = 2;
  static int i;
  static int i;
};
