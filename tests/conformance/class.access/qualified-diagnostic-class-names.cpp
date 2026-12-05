// [class.access] Qualified declaring classes in access diagnostics (WP-4578).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 33:39 error "'private_field' is a private member of 'N::Outer::Inner'"
//@ diag: 29:9 note "implicitly declared private here"
//@ diag: 37:29 error "friend function 'protected_method' is a protected member of 'N::Outer::Inner'"
//@ diag: 31:10 note "declared protected here"
//@ diag: 49:43 error "calling a private constructor of class 'N::PrivateCtor'"
//@ diag: 46:21 note "implicitly declared private here"
//@ diag: 50:66 error "'member' is a private member of 'Local'"
//@ diag: 50:34 note "implicitly declared private here"
//@ diag: 53:52 error "'protected_method' is a protected member of 'N::Outer::Inner'"
//@ diag: 31:10 note "declared protected here"
//@ diag: 54:48 error "'private_field' is a private member of 'N::Outer::Inner'"
//@ diag: 29:9 note "implicitly declared private here"
//@ diag: 55:36 error "variable of type 'N::PrivateDtor' has private destructor"
//@ diag: 47:46 note "declared private here"
//@ diag: 57:5 error "'member' is a private member of 'N::Unique'"
//@ diag: 40:20 note "implicitly declared private here"
//@ diag: 58:5 error "'member' is a private member of 'N::Inline::Repeated'"
//@ diag: 41:22 note "implicitly declared private here"
//@ diag: 59:5 error "'member' is a private member of 'N::(anonymous namespace)::Anonymous'"
//@ diag: 44:35 note "implicitly declared private here"

namespace N {
struct Outer {
  class Inner {
    int private_field;
  protected:
    void protected_method();
  };
  void inside(Inner &member) { member.private_field = 1; }
};
void out_of_line(Outer::Inner &member);
struct Friend {
  friend void Outer::Inner::protected_method();
};
inline namespace Inline {
class Unique { int member; };
class Repeated { int member; };
}
struct Repeated {};
namespace { class Anonymous { int member; }; }

class PrivateCtor { PrivateCtor(); };
struct PrivateDtor { PrivateDtor(); private: ~PrivateDtor(); };
using ConstructorAlias = PrivateCtor;
void special_members() { ConstructorAlias c; }
void local() { class Local { int member; }; Local object; object.member = 1; }
}

void N::out_of_line(Outer::Inner &member) { member.protected_method(); }
void outside(N::Outer::Inner &member) { member.private_field = 1; }
void check_dtor() { N::PrivateDtor object; }
void inline_names(N::Unique &u, N::Inline::Repeated &r, N::Anonymous &a) {
  u.member = 1;
  r.member = 1;
  a.member = 1;
}
