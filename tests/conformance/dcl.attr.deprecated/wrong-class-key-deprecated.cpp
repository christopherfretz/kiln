// [dcl.attr.deprecated]/4, [dcl.type.elab], [class.friend] (WP-4995):
// an elaborated-type-specifier with a mismatched record class-key (qualified or
// unqualified, non-friend or friend) still diagnoses availability and access
// after reporting the tag-kind mismatch, while enum mismatches stop early.
// Deprecated contexts suppress deprecation warnings but keep tag-mismatch and
// unavailable errors; inherited injected-class-names in friend declarations
// carry no deprecation of their own.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 85:1 error "use of 'N' with tag type that does not match previous declaration"
//@ diag: 69:30 note "previous use is here"
//@ diag: 85:10 warning "'N' is deprecated: n"
//@ diag: 69:12 note "'N' has been explicitly marked deprecated here"
//@ diag: 86:1 error "use of 'U' with tag type that does not match previous declaration"
//@ diag: 70:29 note "previous use is here"
//@ diag: 86:11 warning "'U' is deprecated: u"
//@ diag: 70:11 note "'U' has been explicitly marked deprecated here"
//@ diag: 87:1 error "use of 'UN' with tag type that does not match previous declaration"
//@ diag: 71:45 note "previous use is here"
//@ diag: 87:10 error "'UN' is unavailable: un"
//@ diag: 71:45 note "'UN' has been explicitly marked unavailable here"
//@ diag: 88:1 error "use of 'PN' with tag type that does not match previous declaration"
//@ diag: 75:31 note "previous use is here"
//@ diag: 88:13 warning "'PN' is deprecated: pn"
//@ diag: 75:12 note "'PN' has been explicitly marked deprecated here"
//@ diag: 88:13 error "'PN' is a private member of 'Priv'"
//@ diag: 75:31 note "implicitly declared private here"
//@ diag: 89:1 error "use of 'M' with tag type that does not match previous declaration"
//@ diag: 78:30 note "previous use is here"
//@ diag: 89:14 warning "'M' is deprecated: m"
//@ diag: 78:12 note "'M' has been explicitly marked deprecated here"
//@ diag: 89:12 warning "'Outer' is deprecated: outer"
//@ diag: 77:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 92:1 error "use of 'DS' with tag type that does not match previous declaration"
//@ diag: 80:29 note "previous use is here"
//@ diag: 92:7 warning "'DS' is deprecated: ds"
//@ diag: 80:10 note "'DS' has been explicitly marked deprecated here"
//@ diag: 93:1 error "use of 'US' with tag type that does not match previous declaration"
//@ diag: 81:43 note "previous use is here"
//@ diag: 93:7 error "'US' is unavailable: us"
//@ diag: 81:43 note "'US' has been explicitly marked unavailable here"
//@ diag: 96:1 error "use of 'N' with tag type that does not match previous declaration"
//@ diag: 69:30 note "previous use is here"
//@ diag: 97:1 error "use of 'E' with tag type that does not match previous declaration"
//@ diag: 72:28 note "previous use is here"
//@ diag: 98:1 error "use of 'E' with tag type that does not match previous declaration"
//@ diag: 72:28 note "previous use is here"
//@ diag: 99:1 error "use of 'DE' with tag type that does not match previous declaration"
//@ diag: 82:27 note "previous use is here"
//@ diag: 103:20 warning "'N' is deprecated: n"
//@ diag: 69:12 note "'N' has been explicitly marked deprecated here"
//@ diag: 104:10 error "use of 'N' with tag type that does not match previous declaration"
//@ diag: 69:30 note "previous use is here"
//@ diag: 104:19 warning "'N' is deprecated: n"
//@ diag: 69:12 note "'N' has been explicitly marked deprecated here"
//@ diag: 105:10 error "use of 'UN' with tag type that does not match previous declaration"
//@ diag: 71:45 note "previous use is here"
//@ diag: 105:19 error "'UN' is unavailable: un"
//@ diag: 71:45 note "'UN' has been explicitly marked unavailable here"
//@ diag: 106:17 warning "'DS' is deprecated: ds"
//@ diag: 80:10 note "'DS' has been explicitly marked deprecated here"
//@ diag: 107:10 error "use of 'DS' with tag type that does not match previous declaration"
//@ diag: 80:29 note "previous use is here"
//@ diag: 107:16 warning "'DS' is deprecated: ds"
//@ diag: 80:10 note "'DS' has been explicitly marked deprecated here"
//@ diag: 111:3 error "use of 'N' with tag type that does not match previous declaration"
//@ diag: 69:30 note "previous use is here"
struct P {
  struct [[deprecated("n")]] N {};
  union [[deprecated("u")]] U {};
  struct __attribute__((unavailable("un"))) UN {};
  enum [[deprecated("e")]] E { a };
};
class Priv {
  struct [[deprecated("pn")]] PN {};
};
struct [[deprecated("outer")]] Outer {
  struct [[deprecated("m")]] M {};
};
struct [[deprecated("ds")]] DS {};
struct __attribute__((unavailable("us"))) US {};
enum [[deprecated("de")]] DE { b };

// Qualified record mismatches: wrong-tag + availability (+ access if private).
union P::N* q_dep;
struct P::U* q_union;
union P::UN* q_unav;
union Priv::PN* q_priv;
union Outer::M* q_both;

// Unqualified record mismatches: wrong-tag + availability.
union DS* u_dep;
union US* u_unav;

// Enum mismatches: wrong-tag only, no availability diagnostic.
enum P::N* e_rec;
struct P::E* rec_e;
union P::E* u_e;
struct DE* u_rec_e;

// Friend declarations: qualified, unqualified, local class, and injected.
struct F {
  friend struct P::N;
  friend union P::N;
  friend union P::UN;
  friend struct DS;
  friend union DS;
};

struct [[deprecated]] DepCtx {
  union P::N* q_suppressed;
  union P::UN* q_unav_kept;
  union DS* u_suppressed;
  friend union P::N;
  friend union P::UN;
  friend union DS;
};

void local_friends() {
  struct [[deprecated("loc")]] Loc {};
  struct LF {
    friend struct Loc;
    friend union Loc;
  };
}

struct [[deprecated("base")]] Base {};
struct Derived : Base {
  friend struct Base;
  friend union Base;
};
