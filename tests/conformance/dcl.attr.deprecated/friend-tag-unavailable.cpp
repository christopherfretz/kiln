// [dcl.attr.deprecated]/4, [class.friend] (WP-4865): unavailable
// diagnostics on elaborated friend tags and template-id friends (error in
// normal and deprecated contexts, suppressed only in unavailable contexts,
// silent on friend class template declarations), and deprecation warnings
// emitted alongside wrong-tag mismatch errors on friend and reference tags.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 44:17 error "'Unav' is unavailable: unav"
//@ diag: 40:45 note "'Unav' has been explicitly marked unavailable here"
//@ diag: 45:10 error "'Unav' is unavailable: unav"
//@ diag: 40:45 note "'Unav' has been explicitly marked unavailable here"
//@ diag: 47:17 error "'TUnav<int>' is unavailable: tunav"
//@ diag: 41:64 note "'TUnav<int>' has been explicitly marked unavailable here"
//@ diag: 48:10 error "'TUnav<int>' is unavailable: tunav"
//@ diag: 41:64 note "'TUnav<int>' has been explicitly marked unavailable here"
//@ diag: 49:10 error "use of 'Old' with tag type that does not match previous declaration"
//@ diag: 36:28 note "previous use is here"
//@ diag: 49:16 warning "'Old' is deprecated: x"
//@ diag: 36:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 50:10 error "use of 'Old' with tag type that does not match previous declaration"
//@ diag: 38:34 note "previous use is here"
//@ diag: 50:20 warning "'Old' is deprecated: nsold"
//@ diag: 38:12 note "'Old' has been explicitly marked deprecated here"
//@ diag: 54:17 error "'Unav' is unavailable: unav"
//@ diag: 40:45 note "'Unav' has been explicitly marked unavailable here"
//@ diag: 55:17 error "'TUnav<int>' is unavailable: tunav"
//@ diag: 41:64 note "'TUnav<int>' has been explicitly marked unavailable here"
//@ diag: 63:1 error "use of 'Old' with tag type that does not match previous declaration"
//@ diag: 36:28 note "previous use is here"
//@ diag: 63:7 warning "'Old' is deprecated: x"
//@ diag: 36:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 64:1 error "use of 'Old' with tag type that does not match previous declaration"
//@ diag: 38:34 note "previous use is here"
//@ diag: 64:11 warning "'Old' is deprecated: nsold"
//@ diag: 38:12 note "'Old' has been explicitly marked deprecated here"
struct [[deprecated("x")]] Old {};
namespace ns {
  struct [[deprecated("nsold")]] Old {};
}
struct __attribute__((unavailable("unav"))) Unav {};
template<class T> struct __attribute__((unavailable("tunav"))) TUnav {};

struct S {
  friend struct Unav;
  friend Unav;
  template<class T> friend struct TUnav;
  friend struct TUnav<int>;
  friend TUnav<int>;
  friend union Old;
  friend union ns::Old;
};

struct [[deprecated("dc")]] DepS {
  friend struct Unav;
  friend struct TUnav<int>;
};

struct __attribute__((unavailable("us"))) UnavS {
  friend struct Unav;
  friend struct TUnav<int>;
};

union Old *ref_wrong_tag;
union ns::Old *ref_qual_wrong_tag;
