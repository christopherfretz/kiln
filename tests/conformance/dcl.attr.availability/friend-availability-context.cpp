// [dcl.attr.deprecated]/4, [class.friend] (WP-4848, clang
// ShouldDiagnoseAvailabilityInContext): availability/unavailable checks on
// friend declarations follow the friend's semantic context (enclosing
// namespace for unqualified friend functions, befriending class for friend
// type/class declarations).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 28:19 error "'Unav' is unavailable: u"
//@ diag: 24:42 note "'Unav' has been explicitly marked unavailable here"
//@ diag: 29:19 warning "'Old' is deprecated: x"
//@ diag: 25:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 30:19 error "'Unav' is unavailable: u"
//@ diag: 24:42 note "'Unav' has been explicitly marked unavailable here"
//@ diag: 31:19 warning "'Old' is deprecated: x"
//@ diag: 25:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 30:28 error "'Unav' is unavailable: u"
//@ diag: 24:42 note "'Unav' has been explicitly marked unavailable here"
//@ diag: 31:27 warning "'Old' is deprecated: x"
//@ diag: 25:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 37:20 error "'Unav' is unavailable: u"
//@ diag: 24:42 note "'Unav' has been explicitly marked unavailable here"
//@ diag: 44:25 error "'Unav' is unavailable: u"
//@ diag: 24:42 note "'Unav' has been explicitly marked unavailable here"
struct __attribute__((unavailable("u"))) Unav {};
struct [[deprecated("x")]] Old {};

struct __attribute__((unavailable("ds"))) UDS {
  friend void uf1(Unav*);
  friend void uf2(Old*);
  friend void uf3(Unav*) { Unav x; (void)x; }
  friend void uf4(Old*) { Old x; (void)x; }
  friend struct Unav;
  friend Unav;
};

struct [[deprecated]] DDS {
  friend void df_u(Unav*);
  friend void uf_self(Unav*) __attribute__((unavailable));
};

namespace [[deprecated("ns")]] DN {
  struct S {
    friend void dn_old(Old*);
    friend void dn_unav(Unav*);
  };
}

namespace __attribute__((unavailable("uns"))) UN {
  struct S {
    friend void un_old(Old*);
    friend void un_unav(Unav*);
  };
}
