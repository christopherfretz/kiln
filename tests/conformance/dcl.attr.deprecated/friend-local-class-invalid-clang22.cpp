// [dcl.attr.deprecated]/4, [class.friend]/11 (WP-4848): an invalid
// local-class friend declaration emits only the local-class friend
// error and discards delayed declarator deprecation warnings rather
// than unwrapping the invalid friend to its enclosing namespace.
// See friend-local-class-invalid.cpp for clang < 22 wording.
//@ expect: compile-fail
//@ strict-diags
//@ requires: clang>=22
//@ diag: 19:19 error "cannot define friend function in a local class definition"
//@ diag: 27:19 error "cannot define friend function in a local class definition"
//@ diag: 35:19 error "cannot define friend function in a local class definition"
//@ diag: 35:35 warning "'Old' is deprecated: x"
//@ diag: 14:10 note "'Old' has been explicitly marked deprecated here"
struct [[deprecated("x")]] Old {};

struct [[deprecated]] DS {
  void m() {
    struct L {
      friend void lf(Old*);
    };
  }
};

struct Normal {
  void m() {
    struct L {
      friend void lf(Old*);
    };
  }
};

struct [[deprecated]] DSBody {
  void m() {
    struct L {
      friend void lf_body(Old*) { Old x; (void)x; }
    };
  }
};
