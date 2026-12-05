// WP-4543: [dcl.type.elab]/1 and [dcl.enum]/1 take precedence over ambiguous lookup.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 22:8 error "forward declaration of struct cannot have a nested name specifier"
//@ diag: 23:6 error "forward declaration of enum cannot have a nested name specifier"
//@ diag: 24:12 error "forward declaration of enum cannot have a nested name specifier"
//@ diag: 25:26 error "forward declaration of struct cannot have a nested name specifier"

namespace Tags {
  struct Plain;
  enum Unscoped : int;
  enum class Scoped : int;
  template<class T> struct Template;
  inline namespace I {
    struct Plain;
    enum Unscoped : int;
    enum class Scoped : int;
    template<class T> struct Template;
  }
}
struct Tags::Plain;
enum Tags::Unscoped : int;
enum class Tags::Scoped : int;
template<class T> struct Tags::Template;
