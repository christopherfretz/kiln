// clang extension preferred_type ([dcl.attr.grammar]/6, a vendor
// attribute): its argument is a type-id whose names are looked up where the
// attribute is written ([basic.lookup.unqual]/1), in both spellings and
// through a macro. A name that is not found is an error, in a template too
// when it is not dependent ([temp.res.general]/1); a member declared later
// in the class is not found, as an attribute is no complete-class context
// ([class.mem.general]/7).
//@ expect: compile-fail
//@ diag: 25:33 error "unknown type name 'K'"
//@ diag: 26:27 error "unknown type name 'K'"
//@ diag: 27:44 error "no type named 'missing' in namespace 'other'"
//@ diag: 28:13 error "unknown type name 'K'"
//@ diag: 33:27 error "unknown type name 'Later'"
//@ diag: 34:48 error "unknown type name 'Later'"
//@ diag: 39:27 error "unknown type name 'Undeclared'"
//@ diag: 43:27 error "expected a type"
//@ diag: 44:36 error "expected ')'"
//@ diag: 45:30 error "expected ')'"
#define PREFERRED(T) __attribute__((preferred_type(T)))
namespace other {
enum class K { a };
}
namespace legacy {
struct S {
  __attribute__((preferred_type(K))) unsigned a : 1;
  [[clang::preferred_type(K)]] unsigned b : 1;
  __attribute__((__preferred_type__(other::missing))) unsigned c : 1;
  PREFERRED(K) unsigned d : 1;
  PREFERRED(other::K) unsigned e : 1;
};
}
struct Order {
  [[clang::preferred_type(Later)]] unsigned a : 1;
  unsigned b : 1 __attribute__((preferred_type(Later)));
  enum Later { x };
  [[clang::preferred_type(Later)]] unsigned c : 1;
};
template <class T> struct Pattern {
  [[clang::preferred_type(Undeclared)]] unsigned a : 1;
  [[clang::preferred_type(typename T::type)]] unsigned b : 1;
};
struct Syntax {
  [[clang::preferred_type(1)]] unsigned a : 1;
  __attribute__((preferred_type(int, int))) unsigned b : 1;
  [[clang::preferred_type(int...)]] unsigned c : 1;
};
